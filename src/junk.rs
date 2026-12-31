//! CleanMyMac-inspired System Junk, Cache & Temp Files scanner and safe cleaner.
//! Strictly targets regenerable caches, stale user temp files, Trash, and APT/journal archives —
//! NEVER touches user documents, browser logins/cookies/bookmarks, active runtime sockets/locks,
//! symlink targets, or ComfyUI outputs/models.

use std::fs;
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use walkdir::WalkDir;

use crate::cleaner::{run_privileged_sh, ActionResult};
use crate::monitor::format_bytes;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JunkKind {
    ComfyTempCache,
    AiGpuShaders,
    BrowserCaches,
    DesktopAppCaches,
    UserTempFiles,
    DesktopTrash,
    SystemAptJournal,
}

#[derive(Debug, Clone)]
pub struct JunkCategory {
    pub kind: JunkKind,
    pub title: String,
    pub subtitle: String,
    pub paths: Vec<PathBuf>,
    pub bytes: u64,
    pub file_count: u64,
    pub selected_default: bool,
    pub requires_admin: bool,
}

#[derive(Debug, Clone, Default)]
pub struct JunkScanReport {
    pub categories: Vec<JunkCategory>,
    pub total_bytes: u64,
    pub total_files: u64,
}

fn home_dir() -> PathBuf {
    std::env::var("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("/tmp"))
}

pub fn measure_dir_contents(path: &Path) -> (u64, u64) {
    if !path.exists() {
        return (0, 0);
    }
    let Ok(root_meta) = fs::symlink_metadata(path) else {
        return (0, 0);
    };
    if root_meta.file_type().is_symlink() {
        return (0, 0);
    }
    if root_meta.is_file() {
        return (root_meta.len(), 1);
    }

    let mut bytes = 0u64;
    let mut count = 0u64;
    for entry in WalkDir::new(path).follow_links(false).into_iter().flatten() {
        if entry.file_type().is_file() {
            if let Ok(meta) = entry.metadata() {
                bytes = bytes.saturating_add(meta.len());
                count += 1;
            }
        }
    }
    (bytes, count)
}

pub fn is_safe_tmp_entry(name: &str) -> bool {
    // Never touch hidden dotfiles/dotdirs (.X0-lock, .X11-unix, .ICE-unix, .org.chromium.*, .mount_*)
    if name.is_empty() || name.starts_with('.') {
        return false;
    }
    let low = name.to_ascii_lowercase();
    let blocked_prefixes = [
        "systemd-private-",
        "ssh-",
        "pulse-",
        "pipewire",
        "dbus-",
        "wayland-",
        "comfyui-app",
        "snap-private-",
        "snap.",
        "runtime-",
        "tmux-",
        "org.chromium.",
        "com.google.",
        "scoped_dir",
        "rocmsmi_",
        "ollama",
        "vscode-",
        "antigravity",
        "chromium",
        "brave",
        "firefox",
        "mozilla",
        "electron",
        "gvfs-",
        "tracker-",
        "pymp-",
        "torch",
    ];
    if blocked_prefixes.iter().any(|p| low.starts_with(p)) {
        return false;
    }
    if low.ends_with(".sock") || low.ends_with(".lock") || low.ends_with(".pid") {
        return false;
    }
    true
}

fn dir_contains_special_ipc(path: &Path) -> bool {
    for entry in WalkDir::new(path).max_depth(4).follow_links(false).into_iter().flatten() {
        let ft = entry.file_type();
        if ft.is_socket() || ft.is_fifo() || ft.is_char_device() || ft.is_block_device() {
            return true;
        }
    }
    false
}

fn collect_safe_user_tmp_entries_in(bases: &[&Path], min_age: Duration) -> Vec<PathBuf> {
    let uid = unsafe { libc::getuid() };
    let now = SystemTime::now();
    let mut out = Vec::new();

    for &base in bases {
        let Ok(rd) = fs::read_dir(base) else {
            continue;
        };
        for entry in rd.flatten() {
            let name = entry.file_name();
            let name_s = name.to_string_lossy();
            if !is_safe_tmp_entry(&name_s) {
                continue;
            }
            let p = entry.path();
            let Ok(meta) = fs::symlink_metadata(&p) else {
                continue;
            };
            if meta.uid() != uid {
                continue;
            }
            // Skip read-only lock/boot state files (owner write bit unset)
            if (meta.mode() & 0o200) == 0 {
                continue;
            }
            let ft = meta.file_type();
            if !(ft.is_file() || ft.is_dir()) {
                continue;
            }
            if let Ok(mtime) = meta.modified() {
                if let Ok(age) = now.duration_since(mtime) {
                    if age < min_age {
                        continue;
                    }
                }
            }
            if ft.is_dir() && dir_contains_special_ipc(&p) {
                continue;
            }
            out.push(p);
        }
    }
    out
}

fn collect_safe_user_tmp_entries() -> Vec<PathBuf> {
    collect_safe_user_tmp_entries_in(
        &[Path::new("/tmp"), Path::new("/var/tmp")],
        Duration::from_secs(3600), // Only remove stale user temp entries older than 1 hour
    )
}

fn measure_apt_deb_cache() -> (u64, u64) {
    let dir = Path::new("/var/cache/apt/archives");
    let Ok(rd) = fs::read_dir(dir) else {
        return (0, 0);
    };
    let mut bytes = 0u64;
    let mut count = 0u64;
    for entry in rd.flatten() {
        let p = entry.path();
        if p.extension().and_then(|e| e.to_str()) == Some("deb") {
            if let Ok(meta) = entry.metadata() {
                bytes = bytes.saturating_add(meta.len());
                count += 1;
            }
        }
    }
    (bytes, count)
}

pub fn scan_junk() -> JunkScanReport {
    let home = home_dir();
    let cache = home.join(".cache");

    // 1. ComfyUI Temp & App Cache (never touches ComfyUI/output or models)
    let comfy_paths: Vec<PathBuf> = vec![
        home.join("ComfyUI/temp"),
        cache.join("comfyui-app"),
        cache.join("comfyui"),
    ]
    .into_iter()
    .filter(|p| p.exists())
    .collect();

    // 2. AI & GPU Shader / Package Caches (ROCm comgr, Mesa, PyTorch, Triton, pip, uv)
    let ai_shader_paths: Vec<PathBuf> = vec![
        cache.join("comgr"),
        cache.join("mesa_shader_cache"),
        cache.join("mesa_shader_cache_db"),
        cache.join("radv_builtin_shaders"),
        cache.join("nvidia"),
        cache.join("torch"),
        cache.join("triton"),
        cache.join("pip"),
        cache.join("uv"),
    ]
    .into_iter()
    .filter(|p| p.exists())
    .collect();

    // 3. Browser Caches (strictly inside ~/.cache — never logins, cookies, or bookmarks!)
    let browser_paths: Vec<PathBuf> = vec![
        cache.join("BraveSoftware"),
        cache.join("google-chrome"),
        cache.join("chromium"),
        cache.join("mozilla"),
        cache.join("vivaldi"),
        cache.join("microsoft-edge"),
        cache.join("zen"),
    ]
    .into_iter()
    .filter(|p| p.exists())
    .collect();

    // 4. Desktop & App Caches (excludes fontconfig & tracker3 so desktop stays snappy)
    let desktop_paths: Vec<PathBuf> = vec![
        cache.join("thumbnails"),
        cache.join("gnome-software"),
        cache.join("gstreamer-1.0"),
        cache.join("flatpak/system-cache"),
        cache.join("matplotlib"),
        cache.join("motrix-turbo-updater"),
        cache.join("blender"),
        cache.join("godot"),
    ]
    .into_iter()
    .filter(|p| p.exists())
    .collect();

    // 5. User Temp Files (strictly filtered stale entries > 1h)
    let tmp_paths = collect_safe_user_tmp_entries();

    // 6. Desktop Trash
    let trash_paths: Vec<PathBuf> = vec![
        home.join(".local/share/Trash/files"),
        home.join(".local/share/Trash/info"),
    ]
    .into_iter()
    .filter(|p| p.exists())
    .collect();

    let mut categories = Vec::new();

    let mut push_cat = |kind: JunkKind,
                        title: &str,
                        subtitle: &str,
                        paths: Vec<PathBuf>,
                        selected_default: bool| {
        let mut bytes = 0u64;
        let mut files = 0u64;
        for p in &paths {
            let (b, c) = measure_dir_contents(p);
            bytes = bytes.saturating_add(b);
            files = files.saturating_add(c);
        }
        categories.push(JunkCategory {
            kind,
            title: title.to_string(),
            subtitle: subtitle.to_string(),
            paths,
            bytes,
            file_count: files,
            selected_default,
            requires_admin: false,
        });
    };

    push_cat(
        JunkKind::ComfyTempCache,
        "ComfyUI Temp & App Cache",
        "Temp previews, ComfyUI app browser cache & logs (keeps outputs & models safe)",
        comfy_paths,
        true,
    );
    push_cat(
        JunkKind::AiGpuShaders,
        "AI & GPU Shader Caches",
        "ROCm comgr, Mesa/RADV shaders, PyTorch, Triton, pip & uv caches",
        ai_shader_paths,
        true,
    );
    push_cat(
        JunkKind::BrowserCaches,
        "Browser Caches",
        "Brave, Chrome & Firefox cached media only (keeps logins, tabs & bookmarks)",
        browser_paths,
        true,
    );
    push_cat(
        JunkKind::DesktopAppCaches,
        "Desktop & App Caches",
        "Thumbnails, GNOME Software, Flatpak & media caches (rebuilds automatically)",
        desktop_paths,
        true,
    );
    push_cat(
        JunkKind::UserTempFiles,
        "User Temp Files",
        "Stale user temp files in /tmp & /var/tmp (>1h old; skips locks, sockets & browsers)",
        tmp_paths,
        true,
    );
    push_cat(
        JunkKind::DesktopTrash,
        "Desktop Trash",
        "Items currently sitting in your Zorin Trash folder",
        trash_paths,
        false,
    );

    // 7. System APT & Journal (Admin)
    let (apt_bytes, apt_files) = measure_apt_deb_cache();
    categories.push(JunkCategory {
        kind: JunkKind::SystemAptJournal,
        title: "APT Packages & Old Logs (Admin)".to_string(),
        subtitle: "Downloaded .deb installer archives + systemd journals older than 7 days".to_string(),
        paths: vec![PathBuf::from("/var/cache/apt/archives")],
        bytes: apt_bytes,
        file_count: apt_files,
        selected_default: false,
        requires_admin: true,
    });

    let total_bytes: u64 = categories.iter().map(|c| c.bytes).sum();
    let total_files: u64 = categories.iter().map(|c| c.file_count).sum();

    JunkScanReport {
        categories,
        total_bytes,
        total_files,
    }
}

pub fn clear_directory_contents(dir: &Path) -> (u64, u64) {
    if !dir.exists() {
        return (0, 0);
    }
    let Ok(dir_meta) = fs::symlink_metadata(dir) else {
        return (0, 0);
    };
    if dir_meta.file_type().is_symlink() {
        return (0, 0);
    }
    if dir_meta.is_file() {
        if fs::remove_file(dir).is_ok() {
            return (dir_meta.len(), 1);
        }
        return (0, 0);
    }

    let mut freed_bytes = 0u64;
    let mut removed_items = 0u64;

    let Ok(rd) = fs::read_dir(dir) else {
        return (0, 0);
    };
    for entry in rd.flatten() {
        let p = entry.path();
        let Ok(meta) = fs::symlink_metadata(&p) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            // Remove only the symlink itself — NEVER follow into target!
            if fs::remove_file(&p).is_ok() {
                removed_items += 1;
            }
            continue;
        }
        let (b, c) = measure_dir_contents(&p);
        let ok = if meta.is_dir() {
            fs::remove_dir_all(&p).is_ok()
        } else {
            fs::remove_file(&p).is_ok()
        };
        if ok {
            freed_bytes = freed_bytes.saturating_add(b);
            removed_items = removed_items.saturating_add(c.max(1));
        }
    }
    (freed_bytes, removed_items)
}

pub fn clean_selected_junk(categories: &[JunkCategory], selected_kinds: &[JunkKind]) -> ActionResult {
    let mut total_freed = 0u64;
    let mut details = Vec::new();
    let mut ok_all = true;
    let mut cancelled = false;

    for cat in categories {
        if !selected_kinds.contains(&cat.kind) {
            continue;
        }
        if cat.kind == JunkKind::SystemAptJournal {
            let (before_apt, _) = measure_apt_deb_cache();
            let cmd = "apt-get clean && journalctl --vacuum-time=7d >/dev/null 2>&1 || true";
            match run_privileged_sh(cmd) {
                Ok(_) => {
                    let (after_apt, _) = measure_apt_deb_cache();
                    let freed = before_apt.saturating_sub(after_apt);
                    total_freed = total_freed.saturating_add(freed);
                    details.push(format!(
                        "Cleaned APT cache & trimmed old logs ({})",
                        format_bytes(freed)
                    ));
                }
                Err((was_cancelled, msg)) => {
                    cancelled = was_cancelled;
                    ok_all = false;
                    details.push(format!("APT/Journal skipped: {msg}"));
                }
            }
            continue;
        }

        let mut cat_freed = 0u64;
        let mut cat_items = 0u64;
        for p in &cat.paths {
            let (b, c) = if cat.kind == JunkKind::UserTempFiles {
                let Ok(meta) = fs::symlink_metadata(p) else {
                    continue;
                };
                if meta.file_type().is_symlink() {
                    continue;
                }
                let (mb, mc) = measure_dir_contents(p);
                let removed = if meta.is_dir() {
                    fs::remove_dir_all(p).is_ok()
                } else {
                    fs::remove_file(p).is_ok()
                };
                if removed { (mb, mc.max(1)) } else { (0, 0) }
            } else {
                clear_directory_contents(p)
            };
            cat_freed = cat_freed.saturating_add(b);
            cat_items = cat_items.saturating_add(c);
        }
        total_freed = total_freed.saturating_add(cat_freed);
        if cat_freed > 0 || cat_items > 0 {
            details.push(format!(
                "{}: freed {} ({} items)",
                cat.title,
                format_bytes(cat_freed),
                cat_items
            ));
        }
    }

    ActionResult {
        ok: ok_all,
        cancelled,
        title: if total_freed > 0 {
            format!("Cleaned {} of cache & temp files", format_bytes(total_freed))
        } else if cancelled {
            "Admin cleanup cancelled".into()
        } else {
            "Already clean — nothing to remove".into()
        },
        details,
        vram_freed: 0,
        gtt_freed: 0,
        ram_freed: 0,
        disk_freed: total_freed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn test_tmp_safety_filter_real_zorin_entries() {
        // Real entries observed in /tmp on Zorin OS 18.2 that MUST be protected
        assert!(!is_safe_tmp_entry(".X0-lock"));
        assert!(!is_safe_tmp_entry(".X11-unix"));
        assert!(!is_safe_tmp_entry(".ICE-unix"));
        assert!(!is_safe_tmp_entry("org.chromium.Chromium.xEP5pX"));
        assert!(!is_safe_tmp_entry("scoped_dirQ1Fa2H"));
        assert!(!is_safe_tmp_entry("rocmsmi_boot_compute_partition_0.4oTfi6"));
        assert!(!is_safe_tmp_entry("1000-norduserd.sock"));
        assert!(!is_safe_tmp_entry("systemd-private-1234"));
        assert!(!is_safe_tmp_entry("comfyui-app.lock"));
        assert!(!is_safe_tmp_entry("ollama12345"));

        // Safe ordinary temp files
        assert!(is_safe_tmp_entry("random-old-export.tmp"));
        assert!(is_safe_tmp_entry("comfy_preview_batch"));
    }

    #[test]
    fn test_symlink_target_is_never_deleted() {
        let base = std::env::temp_dir().join(format!("amc_test_sym_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let cache_dir = base.join("fake_cache");
        let precious_dir = base.join("precious_outputs");
        fs::create_dir_all(&cache_dir).unwrap();
        fs::create_dir_all(&precious_dir).unwrap();

        let precious_file = precious_dir.join("render.png");
        fs::write(&precious_file, vec![42u8; 4096]).unwrap();
        let junk_file = cache_dir.join("cache_blob.bin");
        fs::write(&junk_file, vec![7u8; 2048]).unwrap();

        // Symlink inside cache pointing at precious_dir
        symlink(&precious_dir, cache_dir.join("link_to_precious")).unwrap();

        let (freed, _items) = clear_directory_contents(&cache_dir);
        assert_eq!(freed, 2048);
        assert!(!junk_file.exists());
        assert!(!cache_dir.join("link_to_precious").exists());
        // Target directory and file MUST still exist completely untouched!
        assert!(precious_file.exists());
        assert_eq!(fs::read(&precious_file).unwrap().len(), 4096);

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn test_readonly_tmp_file_is_skipped() {
        let base = std::env::temp_dir().join(format!("amc_test_ro_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();

        let ro_file = base.join("state_file");
        fs::write(&ro_file, b"lock").unwrap();
        fs::set_permissions(&ro_file, fs::Permissions::from_mode(0o444)).unwrap();

        let rw_file = base.join("stale_dump.tmp");
        fs::write(&rw_file, b"junk1234").unwrap();

        let found = collect_safe_user_tmp_entries_in(&[base.as_path()], Duration::from_secs(0));
        assert!(!found.contains(&ro_file));
        assert!(found.contains(&rw_file));

        let _ = fs::set_permissions(&ro_file, fs::Permissions::from_mode(0o644));
        let _ = fs::remove_dir_all(&base);
    }
}
