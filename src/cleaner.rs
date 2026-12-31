//! Safe model dumping (ComfyUI, Ollama, A1111/Forge, LM Studio),
//! AI process management, and Linux kernel RAM cache / Swap cleanup.

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use serde_json::Value;

use crate::http_local;
use crate::monitor::{command_exists, format_bytes, AiServiceStatus, SystemMonitor};

#[derive(Debug, Clone)]
pub struct ActionResult {
    pub ok: bool,
    pub cancelled: bool,
    pub title: String,
    pub details: Vec<String>,
    pub vram_freed: u64,
    pub gtt_freed: u64,
    pub ram_freed: u64,
    pub disk_freed: u64,
}

impl ActionResult {
    pub fn format_delta(&self) -> String {
        let mut parts = Vec::new();
        if self.vram_freed > 2 * 1024 * 1024 {
            parts.push(format!("{} VRAM", format_bytes(self.vram_freed)));
        }
        if self.gtt_freed > 2 * 1024 * 1024 {
            parts.push(format!("{} GTT", format_bytes(self.gtt_freed)));
        }
        if self.ram_freed > 2 * 1024 * 1024 {
            parts.push(format!("{} RAM", format_bytes(self.ram_freed)));
        }
        if self.disk_freed > 1024 * 1024 {
            parts.push(format!("{} Disk", format_bytes(self.disk_freed)));
        }
        if parts.is_empty() {
            String::new()
        } else {
            format!("Freed {}", parts.join(" · "))
        }
    }
}

fn measure_delta(
    mon: &mut SystemMonitor,
    before_avail: u64,
    before_vram: u64,
    before_gtt: u64,
) -> (u64, u64, u64) {
    let ram = mon.get_ram_stats();
    let gpu = mon.get_gpu_stats();
    (
        before_vram.saturating_sub(gpu.vram_used),
        before_gtt.saturating_sub(gpu.gtt_used),
        ram.available.saturating_sub(before_avail),
    )
}

fn comfyui_queue_busy(url: &str) -> bool {
    if let Ok(resp) = http_local::get_json(&format!("{url}/queue"), 400) {
        if resp.status == 200 {
            if let Ok(v) = serde_json::from_str::<Value>(&resp.body) {
                let run = v.get("queue_running").and_then(|x| x.as_array()).map(|a| a.len()).unwrap_or(0);
                let pend = v.get("queue_pending").and_then(|x| x.as_array()).map(|a| a.len()).unwrap_or(0);
                return run + pend > 0;
            }
        }
    }
    false
}

pub fn unload_comfyui(url: &str, interrupt: bool) -> ActionResult {
    let mut mon = SystemMonitor::new();
    let ram_b = mon.get_ram_stats();
    let gpu_b = mon.get_gpu_stats();
    let mut details = Vec::new();
    let was_busy = comfyui_queue_busy(url);

    if interrupt {
        let _ = http_local::post_json(&format!("{url}/interrupt"), "{}", 2000);
        details.push("Interrupted active ComfyUI generation".to_string());
        thread::sleep(Duration::from_millis(350));
    }

    match http_local::post_json(
        &format!("{url}/free"),
        r#"{"unload_models":true,"free_memory":true}"#,
        6000,
    ) {
        Ok(resp) if resp.status == 200 => {
            if was_busy && !interrupt {
                details.push(
                    "ComfyUI is generating — models queued to unload when finished (use 'Interrupt & Unload' in AI Models to stop immediately)."
                        .to_string(),
                );
            } else {
                details.push("ComfyUI /free acknowledged (unloading models + GC)".to_string());
            }
            thread::sleep(Duration::from_millis(1000));
            let (vf, gf, rf) = measure_delta(&mut mon, ram_b.available, gpu_b.vram_used, gpu_b.gtt_used);
            ActionResult {
                ok: true,
                cancelled: false,
                title: if was_busy && !interrupt {
                    "Queued ComfyUI model unload"
                } else if interrupt {
                    "Interrupted & unloaded ComfyUI"
                } else {
                    "Unloaded ComfyUI models"
                }
                .into(),
                details,
                vram_freed: vf,
                gtt_freed: gf,
                ram_freed: rf,
                disk_freed: 0,
            }
        }
        Ok(resp) => ActionResult {
            ok: false,
            cancelled: false,
            title: "ComfyUI unload failed".into(),
            details: vec![format!("HTTP {} from {url}/free", resp.status)],
            vram_freed: 0,
            gtt_freed: 0,
            ram_freed: 0,
            disk_freed: 0,
        },
        Err(e) => ActionResult {
            ok: false,
            cancelled: false,
            title: "Could not reach ComfyUI".into(),
            details: vec![e],
            vram_freed: 0,
            gtt_freed: 0,
            ram_freed: 0,
            disk_freed: 0,
        },
    }
}

pub fn unload_ollama(url: &str) -> ActionResult {
    let mut mon = SystemMonitor::new();
    let ram_b = mon.get_ram_stats();
    let gpu_b = mon.get_gpu_stats();

    let resp = match http_local::get_json(&format!("{url}/api/ps"), 2500) {
        Ok(r) if r.status == 200 => r,
        Ok(r) => {
            return ActionResult {
                ok: false,
                cancelled: false,
                title: "Ollama API error".into(),
                details: vec![format!("HTTP {}", r.status)],
                vram_freed: 0,
                gtt_freed: 0,
                ram_freed: 0,
                disk_freed: 0,
            }
        }
        Err(e) => {
            return ActionResult {
                ok: false,
                cancelled: false,
                title: "Could not reach Ollama".into(),
                details: vec![e],
                vram_freed: 0,
                gtt_freed: 0,
                ram_freed: 0,
                disk_freed: 0,
            }
        }
    };

    let mut names = Vec::new();
    if let Ok(v) = serde_json::from_str::<Value>(&resp.body) {
        if let Some(arr) = v.get("models").and_then(|m| m.as_array()) {
            for item in arr {
                if let Some(n) = item
                    .get("name")
                    .or_else(|| item.get("model"))
                    .and_then(|x| x.as_str())
                {
                    names.push(n.to_string());
                }
            }
        }
    }

    if names.is_empty() {
        return ActionResult {
            ok: true,
            cancelled: false,
            title: "Ollama has no models loaded".into(),
            details: vec!["Nothing to unload from Ollama".into()],
            vram_freed: 0,
            gtt_freed: 0,
            ram_freed: 0,
            disk_freed: 0,
        };
    }

    let has_cli = command_exists("ollama");
    let mut details = Vec::new();
    let mut unloaded = 0usize;
    let mut failed = 0usize;

    for name in &names {
        let mut ok = false;
        // 1. Fast direct HTTP keep_alive=0 (supports both chat/generate and embedding models)
        let payload = serde_json::json!({"model": name, "keep_alive": 0}).to_string();
        for ep in ["/api/generate", "/api/embed"] {
            if let Ok(r) = http_local::post_json(&format!("{url}{ep}"), &payload, 6000) {
                if r.status == 200 {
                    ok = true;
                    break;
                }
            }
        }

        // 2. CLI fallback (`ollama stop <model>`) if HTTP returned non-200
        if !ok && has_cli {
            if let Ok(st) = Command::new("ollama")
                .args(["stop", name])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
            {
                if st.success() {
                    ok = true;
                }
            }
        }

        if ok {
            unloaded += 1;
            details.push(format!("Unloaded Ollama model: {name}"));
        } else {
            failed += 1;
            details.push(format!("Failed to unload Ollama model: {name}"));
        }
    }

    thread::sleep(Duration::from_millis(600));
    let (vf, gf, rf) = measure_delta(&mut mon, ram_b.available, gpu_b.vram_used, gpu_b.gtt_used);

    ActionResult {
        ok: failed == 0,
        cancelled: false,
        title: if unloaded > 0 {
            format!("Unloaded {unloaded} Ollama model(s)")
        } else {
            "Ollama unload failed".into()
        },
        details,
        vram_freed: vf,
        gtt_freed: gf,
        ram_freed: rf,
        disk_freed: 0,
    }
}

pub fn unload_a1111(url: &str) -> ActionResult {
    let mut mon = SystemMonitor::new();
    let ram_b = mon.get_ram_stats();
    let gpu_b = mon.get_gpu_stats();
    match http_local::post_json(&format!("{url}/sdapi/v1/unload-checkpoint"), "{}", 6000) {
        Ok(r) if r.status == 200 => {
            thread::sleep(Duration::from_millis(800));
            let (vf, gf, rf) = measure_delta(&mut mon, ram_b.available, gpu_b.vram_used, gpu_b.gtt_used);
            ActionResult {
                ok: true,
                cancelled: false,
                title: "Unloaded A1111 / Forge checkpoint".into(),
                details: vec!["Called /sdapi/v1/unload-checkpoint".into()],
                vram_freed: vf,
                gtt_freed: gf,
                ram_freed: rf,
                disk_freed: 0,
            }
        }
        Ok(r) => ActionResult {
            ok: false,
            cancelled: false,
            title: "A1111 unload failed".into(),
            details: vec![format!("HTTP {}", r.status)],
            vram_freed: 0,
            gtt_freed: 0,
            ram_freed: 0,
            disk_freed: 0,
        },
        Err(e) => ActionResult {
            ok: false,
            cancelled: false,
            title: "Could not reach A1111 / Forge".into(),
            details: vec![e],
            vram_freed: 0,
            gtt_freed: 0,
            ram_freed: 0,
            disk_freed: 0,
        },
    }
}

pub fn unload_lmstudio() -> ActionResult {
    if !command_exists("lms") {
        return ActionResult {
            ok: false,
            cancelled: false,
            title: "LM Studio CLI (lms) not found".into(),
            details: vec!["Stop LM Studio from the Processes tab or install `lms` CLI.".into()],
            vram_freed: 0,
            gtt_freed: 0,
            ram_freed: 0,
            disk_freed: 0,
        };
    }
    let mut mon = SystemMonitor::new();
    let ram_b = mon.get_ram_stats();
    let gpu_b = mon.get_gpu_stats();
    match Command::new("lms").args(["unload", "--all"]).output() {
        Ok(out) if out.status.success() => {
            thread::sleep(Duration::from_millis(700));
            let (vf, gf, rf) = measure_delta(&mut mon, ram_b.available, gpu_b.vram_used, gpu_b.gtt_used);
            ActionResult {
                ok: true,
                cancelled: false,
                title: "Unloaded LM Studio models".into(),
                details: vec!["Executed `lms unload --all`".into()],
                vram_freed: vf,
                gtt_freed: gf,
                ram_freed: rf,
                disk_freed: 0,
            }
        }
        Ok(out) => ActionResult {
            ok: false,
            cancelled: false,
            title: "LM Studio unload failed".into(),
            details: vec![String::from_utf8_lossy(&out.stderr).trim().to_string()],
            vram_freed: 0,
            gtt_freed: 0,
            ram_freed: 0,
            disk_freed: 0,
        },
        Err(e) => ActionResult {
            ok: false,
            cancelled: false,
            title: "LM Studio unload error".into(),
            details: vec![e.to_string()],
            vram_freed: 0,
            gtt_freed: 0,
            ram_freed: 0,
            disk_freed: 0,
        },
    }
}

pub fn dump_all_ai_models(services_opt: Option<&[AiServiceStatus]>) -> ActionResult {
    let mut mon = SystemMonitor::new();
    let ram_b = mon.get_ram_stats();
    let gpu_b = mon.get_gpu_stats();

    let owned;
    let services: &[AiServiceStatus] = match services_opt {
        Some(s) => s,
        None => {
            owned = mon.get_snapshot(true).services;
            &owned
        }
    };

    let mut details = Vec::new();
    let mut acted = 0usize;
    let mut errors = 0usize;

    for svc in services {
        if !svc.running || !svc.can_unload {
            continue;
        }
        acted += 1;
        let res = match svc.service_id.as_str() {
            "comfyui" => unload_comfyui(&svc.url, false),
            "ollama" => unload_ollama(&svc.url),
            "a1111" => unload_a1111(&svc.url),
            "lmstudio" => unload_lmstudio(),
            _ => continue,
        };
        details.extend(res.details);
        if !res.ok {
            errors += 1;
        }
    }

    if acted == 0 {
        return ActionResult {
            ok: true,
            cancelled: false,
            title: "No loaded AI models detected".into(),
            details: vec![
                "No active ComfyUI, Ollama, A1111, or LM Studio models were found.".into(),
                "Tip: check Processes to stop custom Python/llama.cpp workers holding VRAM.".into(),
            ],
            vram_freed: 0,
            gtt_freed: 0,
            ram_freed: 0,
            disk_freed: 0,
        };
    }

    let (vf, gf, rf) = measure_delta(&mut mon, ram_b.available, gpu_b.vram_used, gpu_b.gtt_used);
    ActionResult {
        ok: errors == 0,
        cancelled: false,
        title: if errors == 0 {
            "Dumped AI models".into()
        } else {
            "Dumped models with warnings".into()
        },
        details,
        vram_freed: vf,
        gtt_freed: gf,
        ram_freed: rf,
        disk_freed: 0,
    }
}

pub fn stop_or_restart_comfyui(restart: bool) -> ActionResult {
    let mut mon = SystemMonitor::new();
    let ram_b = mon.get_ram_stats();
    let gpu_b = mon.get_gpu_stats();

    if let Ok(home) = std::env::var("HOME") {
        let script = PathBuf::from(home).join("ComfyUI/comfyui_app.sh");
        if script.is_file() {
            if restart {
                // Spawn detached so `exec "$0"` in comfyui_app.sh (when no PIDFILE exists) never blocks us!
                match Command::new(&script)
                    .arg("--restart")
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                {
                    Ok(_) => {
                        thread::sleep(Duration::from_millis(1600));
                        let (vf, gf, rf) = measure_delta(&mut mon, ram_b.available, gpu_b.vram_used, gpu_b.gtt_used);
                        return ActionResult {
                            ok: true,
                            cancelled: false,
                            title: "Restarting ComfyUI server".into(),
                            details: vec![format!("Triggered {} --restart", script.display())],
                            vram_freed: vf,
                            gtt_freed: gf,
                            ram_freed: rf,
                            disk_freed: 0,
                        };
                    }
                    Err(_) => {}
                }
            } else {
                match Command::new(&script).arg("--stop").output() {
                    Ok(out) if out.status.success() => {
                        thread::sleep(Duration::from_millis(1200));
                        let (vf, gf, rf) = measure_delta(&mut mon, ram_b.available, gpu_b.vram_used, gpu_b.gtt_used);
                        return ActionResult {
                            ok: true,
                            cancelled: false,
                            title: "Stopped ComfyUI".into(),
                            details: vec![format!("Executed {} --stop", script.display())],
                            vram_freed: vf,
                            gtt_freed: gf,
                            ram_freed: rf,
                            disk_freed: 0,
                        };
                    }
                    Ok(out) => {
                        return ActionResult {
                            ok: false,
                            cancelled: false,
                            title: "ComfyUI --stop failed".into(),
                            details: vec![String::from_utf8_lossy(&out.stderr).trim().to_string()],
                            vram_freed: 0,
                            gtt_freed: 0,
                            ram_freed: 0,
                            disk_freed: 0,
                        };
                    }
                    Err(_) => {}
                }
            }
        }
    }

    let snap = mon.get_snapshot(true);
    let pids: Vec<i32> = snap
        .processes
        .iter()
        .filter(|p| p.ai_tag == "ComfyUI")
        .map(|p| p.pid)
        .collect();
    if pids.is_empty() {
        return ActionResult {
            ok: true,
            cancelled: false,
            title: "ComfyUI is not running".into(),
            details: Vec::new(),
            vram_freed: 0,
            gtt_freed: 0,
            ram_freed: 0,
            disk_freed: 0,
        };
    }
    stop_pids(&pids, "ComfyUI", false)
}

pub fn stop_ollama_service(pids: &[i32]) -> ActionResult {
    // First check if Ollama is managed as a systemd service (often owned by user `ollama`)
    let is_systemd_active = Command::new("systemctl")
        .args(["is-active", "--quiet", "ollama"])
        .status()
        .map(|s| s.success())
        .unwrap_or(false);

    if is_systemd_active {
        let mut mon = SystemMonitor::new();
        let ram_b = mon.get_ram_stats();
        let gpu_b = mon.get_gpu_stats();
        match run_privileged_sh("systemctl stop ollama") {
            Ok(_) => {
                thread::sleep(Duration::from_millis(800));
                let (vf, gf, rf) = measure_delta(&mut mon, ram_b.available, gpu_b.vram_used, gpu_b.gtt_used);
                return ActionResult {
                    ok: true,
                    cancelled: false,
                    title: "Stopped Ollama service".into(),
                    details: vec!["Executed `systemctl stop ollama`".into()],
                    vram_freed: vf,
                    gtt_freed: gf,
                    ram_freed: rf,
                    disk_freed: 0,
                };
            }
            Err((cancelled, msg)) => {
                return ActionResult {
                    ok: false,
                    cancelled,
                    title: if cancelled {
                        "Authentication cancelled"
                    } else {
                        "Could not stop Ollama service"
                    }
                    .into(),
                    details: vec![msg],
                    vram_freed: 0,
                    gtt_freed: 0,
                    ram_freed: 0,
                    disk_freed: 0,
                };
            }
        }
    }

    stop_pids(pids, "Ollama", false)
}

fn pid_is_alive(pid: i32) -> bool {
    let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
        return false;
    };
    let state = stat
        .rsplit_once(')')
        .and_then(|(_, after)| after.split_whitespace().next())
        .unwrap_or("?");
    !matches!(state, "Z" | "X" | "x")
}

pub fn stop_pids(pids: &[i32], label: &str, force: bool) -> ActionResult {
    let mut mon = SystemMonitor::new();
    let ram_b = mon.get_ram_stats();
    let gpu_b = mon.get_gpu_stats();
    let mut details = Vec::new();
    let sig = if force { libc::SIGKILL } else { libc::SIGTERM };

    let mut sent = Vec::new();
    let mut perm_denied = false;
    for &pid in pids {
        if pid <= 2 || pid == std::process::id() as i32 || !pid_is_alive(pid) {
            continue;
        }
        // Warn if stuck in uninterruptible D state (e.g. amdgpu driver wedge)
        if let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) {
            if let Some((_, after)) = stat.rsplit_once(')') {
                if after.split_whitespace().next() == Some("D") {
                    details.push(format!(
                        "PID {pid} is in uninterruptible D-state (stuck in GPU driver); reboot may be required."
                    ));
                }
            }
        }
        let rc = unsafe { libc::kill(pid, sig) };
        if rc == 0 {
            sent.push(pid);
            details.push(format!(
                "Sent {} to PID {pid}",
                if force { "SIGKILL" } else { "SIGTERM" }
            ));
        } else {
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() == Some(libc::EPERM) {
                perm_denied = true;
                details.push(format!("PID {pid} is owned by another user/service (permission denied)"));
            } else {
                details.push(format!("PID {pid} already exited"));
            }
        }
    }

    if sent.is_empty() {
        return ActionResult {
            ok: !perm_denied,
            cancelled: false,
            title: if perm_denied {
                format!("Permission denied stopping {label}")
            } else {
                format!("{label} already exited")
            },
            details,
            vram_freed: 0,
            gtt_freed: 0,
            ram_freed: 0,
            disk_freed: 0,
        };
    }

    // Wait up to 3.5s for graceful exit
    for _ in 0..14 {
        if sent.iter().all(|&p| !pid_is_alive(p)) {
            break;
        }
        thread::sleep(Duration::from_millis(250));
    }

    let mut alive: Vec<i32> = sent.iter().copied().filter(|&p| pid_is_alive(p)).collect();
    if !alive.is_empty() && !force {
        for &pid in &alive {
            let _ = unsafe { libc::kill(pid, libc::SIGKILL) };
            details.push(format!("Escalated to SIGKILL for PID {pid}"));
        }
        thread::sleep(Duration::from_millis(800));
        alive.retain(|&p| pid_is_alive(p));
    }

    thread::sleep(Duration::from_millis(350));
    let (vf, gf, rf) = measure_delta(&mut mon, ram_b.available, gpu_b.vram_used, gpu_b.gtt_used);

    if !alive.is_empty() {
        return ActionResult {
            ok: false,
            cancelled: false,
            title: format!("{label} could not be stopped"),
            details,
            vram_freed: vf,
            gtt_freed: gf,
            ram_freed: rf,
            disk_freed: 0,
        };
    }

    ActionResult {
        ok: true,
        cancelled: false,
        title: format!("Stopped {label}"),
        details,
        vram_freed: vf,
        gtt_freed: gf,
        ram_freed: rf,
        disk_freed: 0,
    }
}

pub fn run_privileged_sh(shell_cmd: &str) -> Result<std::process::Output, (bool, String)> {
    let is_root = unsafe { libc::geteuid() } == 0;
    let out = if is_root {
        Command::new("/bin/sh").args(["-c", shell_cmd]).output()
    } else if command_exists("pkexec") {
        Command::new("pkexec").args(["/bin/sh", "-c", shell_cmd]).output()
    } else {
        return Err((false, "pkexec not found; run with sudo from terminal.".into()));
    };

    match out {
        Ok(o) => {
            let code = o.status.code().unwrap_or(-1);
            if code == 126 || code == 127 {
                Err((true, "Authentication cancelled by user.".into()))
            } else if !o.status.success() {
                let err = String::from_utf8_lossy(&o.stderr).trim().to_string();
                Err((false, if err.is_empty() { format!("Exit code {code}") } else { err }))
            } else {
                Ok(o)
            }
        }
        Err(e) => Err((false, e.to_string())),
    }
}

pub fn clear_ram_cache(include_swap: bool) -> ActionResult {
    let mut mon = SystemMonitor::new();
    let ram_b = mon.get_ram_stats();
    let gpu_b = mon.get_gpu_stats();

    let mut do_swap = include_swap;
    if do_swap {
        if ram_b.swap_used == 0 {
            do_swap = false;
        } else if ram_b.available < (ram_b.swap_used.saturating_mul(5) / 4) {
            return ActionResult {
                ok: false,
                cancelled: false,
                title: "Not enough free RAM to clear Swap safely".into(),
                details: vec![format!(
                    "Swap used: {}, Available RAM: {}. Dump AI models first.",
                    format_bytes(ram_b.swap_used),
                    format_bytes(ram_b.available)
                )],
                vram_freed: 0,
                gtt_freed: 0,
                ram_freed: 0,
                disk_freed: 0,
            };
        }
    }

    let mut cmd = String::from(
        "sync && echo 3 > /proc/sys/vm/drop_caches && ([ -w /proc/sys/vm/compact_memory ] && echo 1 > /proc/sys/vm/compact_memory || true)",
    );
    if do_swap {
        cmd.push_str(" && swapoff -a && swapon -a");
    }

    match run_privileged_sh(&cmd) {
        Ok(_) => {
            thread::sleep(Duration::from_millis(350));
            let ram_a = mon.get_ram_stats();
            let gpu_a = mon.get_gpu_stats();
            let cache_freed = ram_b.reclaimable_cache().saturating_sub(ram_a.reclaimable_cache());
            let avail_gained = ram_a.available.saturating_sub(ram_b.available);
            let swap_freed = ram_b.swap_used.saturating_sub(ram_a.swap_used);
            let vram_freed = gpu_b.vram_used.saturating_sub(gpu_a.vram_used);
            let gtt_freed = gpu_b.gtt_used.saturating_sub(gpu_a.gtt_used);

            let mut details = vec![format!(
                "Flushed Linux page cache, dentries & inodes (cache reduced by {})",
                format_bytes(cache_freed)
            )];
            if do_swap && swap_freed > 0 {
                details.push(format!("Cleared {} from Swap", format_bytes(swap_freed)));
            }

            ActionResult {
                ok: true,
                cancelled: false,
                title: if do_swap {
                    "Cleared RAM cache & Swap"
                } else {
                    "Cleared RAM cache"
                }
                .into(),
                details,
                vram_freed,
                gtt_freed,
                ram_freed: cache_freed.max(avail_gained),
                disk_freed: 0,
            }
        }
        Err((cancelled, msg)) => ActionResult {
            ok: false,
            cancelled,
            title: if cancelled {
                "Authentication cancelled"
            } else {
                "Failed to clear RAM cache"
            }
            .into(),
            details: vec![msg],
            vram_freed: 0,
            gtt_freed: 0,
            ram_freed: 0,
            disk_freed: 0,
        },
    }
}

pub fn full_cleanup(include_swap: bool) -> ActionResult {
    let mut mon = SystemMonitor::new();
    let ram_b = mon.get_ram_stats();
    let gpu_b = mon.get_gpu_stats();

    let dump = dump_all_ai_models(None);
    thread::sleep(Duration::from_millis(500));
    let cache = clear_ram_cache(include_swap);

    let mut details = dump.details;
    details.extend(cache.details);

    let ram_a = mon.get_ram_stats();
    let gpu_a = mon.get_gpu_stats();
    let vram_freed = gpu_b.vram_used.saturating_sub(gpu_a.vram_used);
    let gtt_freed = gpu_b.gtt_used.saturating_sub(gpu_a.gtt_used);
    let cache_freed = ram_b.reclaimable_cache().saturating_sub(ram_a.reclaimable_cache());
    let avail_gained = ram_a.available.saturating_sub(ram_b.available);

    ActionResult {
        ok: dump.ok && (cache.ok || cache.cancelled),
        cancelled: cache.cancelled,
        title: if cache.cancelled {
            "Dumped AI models (RAM cache skipped)"
        } else if dump.ok && cache.ok {
            "Smart Clean complete"
        } else {
            "Smart Clean finished with warnings"
        }
        .into(),
        details,
        vram_freed,
        gtt_freed,
        ram_freed: cache_freed.max(avail_gained),
        disk_freed: 0,
    }
}

pub fn send_desktop_notification(summary: &str, body: &str) {
    if command_exists("notify-send") {
        let _ = Command::new("notify-send")
            .args(["-i", "ai-memory-cleaner", summary, body])
            .spawn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    /// Real-world simulation: Mock ComfyUI server (idle + generating) responding to /queue, /interrupt, /free.
    #[test]
    fn test_real_world_comfyui_idle_and_busy_unload() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = Arc::new(Mutex::new(Vec::<String>::new()));
        let seen_cl = seen.clone();

        // Spawn server handling 4 requests:
        // 1-2: busy queue + /free without interrupt
        // 3-5: busy queue + /interrupt + /free with interrupt
        thread::spawn(move || {
            for _ in 0..5 {
                let Ok((mut sock, _)) = listener.accept() else { break };
                let mut buf = [0u8; 2048];
                let n = sock.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let first_line = req.lines().next().unwrap_or("").to_string();
                seen_cl.lock().unwrap().push(first_line.clone());

                let (body, status) = if first_line.starts_with("GET /queue") {
                    (r#"{"queue_running":[["job1"]],"queue_pending":[]}"#, "200 OK")
                } else if first_line.starts_with("POST /interrupt") {
                    ("", "200 OK")
                } else if first_line.starts_with("POST /free") {
                    assert!(req.contains("unload_models"));
                    assert!(req.contains("free_memory"));
                    ("", "200 OK")
                } else {
                    ("", "404 Not Found")
                };

                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(resp.as_bytes());
            }
        });

        let url = format!("http://127.0.0.1:{port}");
        let r1 = unload_comfyui(&url, false);
        assert!(r1.ok);
        assert!(r1.title.contains("Queued"), "Expected queued notice while busy, got: {}", r1.title);

        let r2 = unload_comfyui(&url, true);
        assert!(r2.ok);
        assert!(r2.title.contains("Interrupted"), "Expected interrupted notice, got: {}", r2.title);

        let log = seen.lock().unwrap();
        assert!(log.iter().any(|l| l.starts_with("POST /interrupt")));
        assert!(log.iter().filter(|l| l.starts_with("POST /free")).count() == 2);
    }

    /// Real-world simulation: Mock Ollama server with both a chat model AND an embedding model!
    #[test]
    fn test_real_world_ollama_chat_and_embed_unload() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = Arc::new(Mutex::new(Vec::<String>::new()));
        let seen_cl = seen.clone();

        thread::spawn(move || {
            for _ in 0..4 {
                let Ok((mut sock, _)) = listener.accept() else { break };
                let mut buf = [0u8; 2048];
                let n = sock.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let first_line = req.lines().next().unwrap_or("").to_string();
                seen_cl.lock().unwrap().push(first_line.clone());

                let (status, body) = if first_line.starts_with("GET /api/ps") {
                    (
                        "200 OK",
                        r#"{"models":[{"name":"qwen2.5:14b","size_vram":9500000000},{"name":"nomic-embed-text:latest","size_vram":300000000}]}"#,
                    )
                } else if first_line.starts_with("POST /api/generate") && req.contains("nomic-embed-text") {
                    // Real Ollama returns 400 on /api/generate for embedding-only models!
                    ("400 Bad Request", r#"{"error":"model does not support generate"}"#)
                } else if first_line.starts_with("POST /api/generate") || first_line.starts_with("POST /api/embed") {
                    assert!(req.contains("\"keep_alive\":0"));
                    ("200 OK", r#"{"done":true}"#)
                } else {
                    ("404 Not Found", "")
                };

                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(resp.as_bytes());
            }
        });

        let res = unload_ollama(&format!("http://127.0.0.1:{port}"));
        assert!(res.ok, "Expected Ollama unload to succeed: {:?}", res.details);
        assert!(res.title.contains("2 Ollama"), "Got title: {}", res.title);
        let log = seen.lock().unwrap();
        assert!(log.iter().any(|l| l.starts_with("POST /api/embed")), "Must fallback to /api/embed for embedding models!");
    }

    /// Real-world simulation: Spawn a stubborn child process and verify graceful SIGTERM termination!
    #[test]
    fn test_real_world_stop_process() {
        let mut child = Command::new("sleep").arg("30").spawn().unwrap();
        let pid = child.id() as i32;
        assert!(pid_is_alive(pid));

        let res = stop_pids(&[pid], "test-sleep", false);
        assert!(res.ok, "Expected stop_pids to terminate child: {:?}", res.details);
        assert!(!pid_is_alive(pid));
        let _ = child.wait();
    }
}
