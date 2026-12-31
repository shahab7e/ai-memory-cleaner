//! Native Linux & AMD ROCm/NVIDIA telemetry: RAM, Swap, CPU, VRAM, GTT,
//! GPU temp/load, AI services (ComfyUI, Ollama, A1111, LM Studio), and GPU processes.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

use crate::http_local;

const PROTECTED_PROCESS_NAMES: &[&str] = &[
    "systemd",
    "init",
    "gnome-shell",
    "xwayland",
    "xorg",
    "mutter",
    "kwin_wayland",
    "kwin_x11",
    "plasmashell",
    "cinnamon",
    "xfwm4",
    "sway",
    "hyprland",
    "gdm",
    "gdm3",
    "gdm-wayland-session",
    "gdm-x-session",
    "lightdm",
    "sddm",
    "dbus-daemon",
    "dbus-broker",
    "pipewire",
    "pipewire-pulse",
    "wireplumber",
    "pulseaudio",
    "xdg-desktop-portal",
    "xdg-desktop-portal-gnome",
    "xdg-desktop-portal-gtk",
    "nautilus",
    "gjs",
    "at-spi-bus-launcher",
    "at-spi2-registryd",
    "ibus-daemon",
    "polkitd",
    "polkit-gnome-authentication-agent-1",
    "ai-memory-cleaner",
];

const PROTECTED_PREFIXES: &[&str] = &[
    "gsd-",
    "gvfs",
    "xdg-desktop-por",
    "gnome-session",
    "gnome-keyring",
    "gdm-wayland",
    "gdm-x-session",
    "at-spi",
    "polkit",
    "evolution-",
    "zorin-",
    "ai-memory-clean",
];

const AI_CMD_PATTERNS: &[(&str, &str)] = &[
    ("comfyui", "ComfyUI"),
    ("comfy_ui", "ComfyUI"),
    ("ollama", "Ollama"),
    ("llama-server", "llama.cpp"),
    ("llama_cpp", "llama.cpp"),
    ("llama-cli", "llama.cpp"),
    ("koboldcpp", "KoboldCpp"),
    ("lm-studio", "LM Studio"),
    ("lmstudio", "LM Studio"),
    ("vllm", "vLLM"),
    ("sglang", "SGLang"),
    ("invokeai", "InvokeAI"),
    ("fooocus", "Fooocus"),
    ("sd.next", "SD.Next"),
    ("stable-diffusion-webui", "A1111 / Forge"),
    ("webui-forge", "SD Forge"),
    ("automatic1111", "A1111 WebUI"),
    ("text-generation", "Text Gen WebUI"),
    ("tabbyapi", "TabbyAPI"),
    ("exllamav2", "ExLlamaV2"),
    ("open-webui", "Open WebUI"),
    ("whisper", "Whisper"),
    ("diffusers", "Diffusers"),
    ("transformers", "Transformers"),
    ("pytorch", "PyTorch"),
    ("torch", "PyTorch"),
    ("gradio", "Gradio AI"),
];

pub fn format_bytes(bytes: u64) -> String {
    if bytes == 0 {
        return "0 B".to_string();
    }
    const UNITS: &[&str] = &["B", "KiB", "MiB", "GiB", "TiB"];
    let mut val = bytes as f64;
    let mut idx = 0usize;
    while val >= 1024.0 && idx < UNITS.len() - 1 {
        val /= 1024.0;
        idx += 1;
    }
    match idx {
        0 => format!("{} B", bytes),
        1 => format!("{:.0} KiB", val),
        2 => {
            if val >= 100.0 {
                format!("{:.0} MiB", val)
            } else {
                format!("{:.1} MiB", val)
            }
        }
        _ => format!("{:.1} {}", val, UNITS[idx]),
    }
}

pub fn format_bytes_short(bytes: u64) -> String {
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GIB {
        format!("{:.1}G", b / GIB)
    } else if b >= MIB {
        format!("{:.0}M", b / MIB)
    } else {
        "0M".to_string()
    }
}

pub fn parse_size_to_bytes(text: &str) -> u64 {
    let mut parts = text.split_whitespace();
    let Some(num_str) = parts.next() else {
        return 0;
    };
    let Ok(val) = num_str.parse::<f64>() else {
        return 0;
    };
    let unit = parts.next().unwrap_or("").to_ascii_lowercase();
    let mult: f64 = match unit.as_str() {
        "k" | "kb" | "kib" => 1024.0,
        "m" | "mb" | "mib" => 1024.0 * 1024.0,
        "g" | "gb" | "gib" => 1024.0 * 1024.0 * 1024.0,
        _ => 1.0,
    };
    (val * mult).max(0.0) as u64
}

pub fn command_exists(bin: &str) -> bool {
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in path_var.split(':') {
            let full = Path::new(dir).join(bin);
            if full.is_file() {
                return true;
            }
        }
    }
    false
}

#[derive(Debug, Clone, Default)]
pub struct RamStats {
    pub total: u64,
    pub used: u64,
    pub available: u64,
    pub free: u64,
    pub cached: u64,
    pub buffers: u64,
    pub swap_total: u64,
    pub swap_used: u64,
}

impl RamStats {
    pub fn reclaimable_cache(&self) -> u64 {
        self.cached.saturating_add(self.buffers)
    }

    pub fn used_percent(&self) -> f64 {
        if self.total == 0 {
            return 0.0;
        }
        ((self.used as f64 / self.total as f64) * 100.0).clamp(0.0, 100.0)
    }

    pub fn total_occupied_percent(&self) -> f64 {
        if self.total == 0 {
            return 0.0;
        }
        let occ = self.total.saturating_sub(self.free);
        ((occ as f64 / self.total as f64) * 100.0).clamp(0.0, 100.0)
    }

    pub fn swap_percent(&self) -> f64 {
        if self.swap_total == 0 {
            return 0.0;
        }
        ((self.swap_used as f64 / self.swap_total as f64) * 100.0).clamp(0.0, 100.0)
    }
}

#[derive(Debug, Clone, Default)]
pub struct GpuStats {
    pub available: bool,
    pub vendor: String,
    pub name: String,
    pub short_name: String,
    pub vram_total: u64,
    pub vram_used: u64,
    pub gtt_total: u64,
    pub gtt_used: u64,
    pub busy_percent: Option<u32>,
    pub temp_c: Option<u32>,
}

impl GpuStats {
    pub fn vram_free(&self) -> u64 {
        self.vram_total.saturating_sub(self.vram_used)
    }

    pub fn vram_percent(&self) -> f64 {
        if self.vram_total == 0 {
            return 0.0;
        }
        ((self.vram_used as f64 / self.vram_total as f64) * 100.0).clamp(0.0, 100.0)
    }

    pub fn gtt_percent(&self) -> f64 {
        if self.gtt_total == 0 {
            return 0.0;
        }
        ((self.gtt_used as f64 / self.gtt_total as f64) * 100.0).clamp(0.0, 100.0)
    }
}

#[derive(Debug, Clone)]
pub struct AiServiceStatus {
    pub service_id: String,
    pub name: String,
    pub url: String,
    pub running: bool,
    pub busy: bool,
    pub summary: String,
    pub loaded_models: Vec<String>,
    pub vram_reported: u64,
    pub can_unload: bool,
    pub can_stop: bool,
    pub can_restart: bool,
    pub pids: Vec<i32>,
}

#[derive(Debug, Clone)]
pub struct ProcessMemInfo {
    pub pid: i32,
    pub display_name: String,
    pub cmdline: String,
    pub vram_bytes: u64,
    pub gtt_bytes: u64,
    pub ram_bytes: u64,
    pub is_ai: bool,
    pub ai_tag: String,
    pub is_protected: bool,
    pub state: char,
}

#[derive(Debug, Clone)]
pub struct SystemSnapshot {
    pub ram: RamStats,
    pub gpu: GpuStats,
    pub cpu_percent: f64,
    pub services: Vec<AiServiceStatus>,
    pub processes: Vec<ProcessMemInfo>,
}

pub struct SystemMonitor {
    amd_card_path: Option<PathBuf>,
    amd_hwmon_temp: Option<PathBuf>,
    gpu_name_cache: Option<String>,
    gpu_short_name_cache: Option<String>,
    has_nvidia_smi: bool,
    has_lms: bool,
    own_pid: i32,
    page_size: u64,
    prev_cpu: Option<(u64, u64)>,
}

impl SystemMonitor {
    pub fn new() -> Self {
        let amd_card_path = Self::find_amd_card_path();
        let amd_hwmon_temp = amd_card_path
            .as_deref()
            .and_then(Self::find_amd_hwmon_temp);
        let page_size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(4096) as u64;

        let mut mon = Self {
            amd_card_path,
            amd_hwmon_temp,
            gpu_name_cache: None,
            gpu_short_name_cache: None,
            has_nvidia_smi: command_exists("nvidia-smi"),
            has_lms: command_exists("lms"),
            own_pid: std::process::id() as i32,
            page_size,
            prev_cpu: None,
        };
        // Prime initial CPU counter so the next reading is immediately accurate
        let _ = mon.read_cpu_percent();
        mon
    }

    fn find_amd_card_path() -> Option<PathBuf> {
        let mut best: Option<(u64, PathBuf)> = None;
        let Ok(entries) = fs::read_dir("/sys/class/drm") else {
            return None;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name_s = name.to_string_lossy();
            if !name_s.starts_with("card") || name_s.contains('-') {
                continue;
            }
            let dev = entry.path().join("device");
            let vram_total_path = dev.join("mem_info_vram_total");
            if let Some(total) = Self::read_u64_file(&vram_total_path) {
                if total > 0 && best.as_ref().map(|(t, _)| total > *t).unwrap_or(true) {
                    best = Some((total, dev));
                }
            }
        }
        best.map(|(_, p)| p)
    }

    fn find_amd_hwmon_temp(card_dev: &Path) -> Option<PathBuf> {
        let hwmon_dir = card_dev.join("hwmon");
        let Ok(entries) = fs::read_dir(hwmon_dir) else {
            return None;
        };
        for entry in entries.flatten() {
            let temp1 = entry.path().join("temp1_input");
            if temp1.is_file() {
                return Some(temp1);
            }
        }
        None
    }

    fn read_u64_file(path: &Path) -> Option<u64> {
        fs::read_to_string(path).ok()?.trim().parse::<u64>().ok()
    }

    fn detect_amd_gpu_name(&mut self, card_path: &Path) -> (String, String) {
        if let (Some(full), Some(short)) = (&self.gpu_name_cache, &self.gpu_short_name_cache) {
            return (full.clone(), short.clone());
        }

        let mut detected = None;

        // 1. Try vulkaninfo --summary (accurate for latest RDNA4 RX 9070 XT etc.)
        if command_exists("vulkaninfo") {
            if let Ok(output) = Command::new("vulkaninfo").arg("--summary").output() {
                if output.status.success() {
                    let stdout = String::from_utf8_lossy(&output.stdout);
                    for line in stdout.lines() {
                        if line.contains("deviceName") && !line.to_ascii_lowercase().contains("llvmpipe") {
                            if let Some((_, rhs)) = line.split_once('=') {
                                let mut name = rhs.trim().to_string();
                                if let Some(idx) = name.find("(RADV") {
                                    name = name[..idx].trim().to_string();
                                }
                                if !name.is_empty() {
                                    detected = Some(name);
                                    break;
                                }
                            }
                        }
                    }
                }
            }
        }

        // 2. Fallback to sysfs product_name
        if detected.is_none() {
            if let Ok(s) = fs::read_to_string(card_path.join("product_name")) {
                let s = s.trim();
                if !s.is_empty() {
                    detected = Some(s.to_string());
                }
            }
        }

        let full = detected.unwrap_or_else(|| "AMD Radeon GPU".to_string());
        let short = full
            .replace("AMD Radeon ", "")
            .replace("NVIDIA GeForce ", "")
            .trim()
            .to_string();
        let short = if short.is_empty() { full.clone() } else { short };

        self.gpu_name_cache = Some(full.clone());
        self.gpu_short_name_cache = Some(short.clone());
        (full, short)
    }

    pub fn read_cpu_percent(&mut self) -> f64 {
        let Ok(content) = fs::read_to_string("/proc/stat") else {
            return 0.0;
        };
        let Some(first_line) = content.lines().next() else {
            return 0.0;
        };
        let nums: Vec<u64> = first_line
            .split_whitespace()
            .skip(1)
            .filter_map(|s| s.parse::<u64>().ok())
            .collect();
        if nums.len() < 4 {
            return 0.0;
        }
        let idle = nums[3].saturating_add(*nums.get(4).unwrap_or(&0));
        let total: u64 = nums.iter().sum();

        let pct = if let Some((prev_total, prev_idle)) = self.prev_cpu {
            let dt = total.saturating_sub(prev_total);
            let di = idle.saturating_sub(prev_idle);
            if dt > 0 {
                ((dt.saturating_sub(di)) as f64 / dt as f64) * 100.0
            } else {
                0.0
            }
        } else {
            0.0
        };
        self.prev_cpu = Some((total, idle));
        pct.clamp(0.0, 100.0)
    }

    pub fn get_ram_stats(&self) -> RamStats {
        let mut map: HashMap<String, u64> = HashMap::with_capacity(48);
        if let Ok(content) = fs::read_to_string("/proc/meminfo") {
            for line in content.lines() {
                if let Some((key, rest)) = line.split_once(':') {
                    if let Some(val_str) = rest.split_whitespace().next() {
                        if let Ok(kb) = val_str.parse::<u64>() {
                            map.insert(key.to_string(), kb * 1024);
                        }
                    }
                }
            }
        }

        let total = *map.get("MemTotal").unwrap_or(&0);
        let free = *map.get("MemFree").unwrap_or(&0);
        let available = *map.get("MemAvailable").unwrap_or(&free);
        let buffers = *map.get("Buffers").unwrap_or(&0);
        let cached = map
            .get("Cached")
            .copied()
            .unwrap_or(0)
            .saturating_add(map.get("SReclaimable").copied().unwrap_or(0));
        // Matches `free -h` "used" formula: total - available (or total - free - buffers - cache)
        let used = total.saturating_sub(available);
        let swap_total = *map.get("SwapTotal").unwrap_or(&0);
        let swap_free = *map.get("SwapFree").unwrap_or(&0);
        let swap_used = swap_total.saturating_sub(swap_free);

        RamStats {
            total,
            used,
            available,
            free,
            cached,
            buffers,
            swap_total,
            swap_used,
        }
    }

    pub fn get_gpu_stats(&mut self) -> GpuStats {
        // 1. AMD sysfs direct read (~0.05ms, zero subprocess spawning)
        if let Some(card_path) = self.amd_card_path.clone() {
            let vram_total = Self::read_u64_file(&card_path.join("mem_info_vram_total")).unwrap_or(0);
            if vram_total > 0 {
                let vram_used = Self::read_u64_file(&card_path.join("mem_info_vram_used")).unwrap_or(0);
                let gtt_total = Self::read_u64_file(&card_path.join("mem_info_gtt_total")).unwrap_or(0);
                let gtt_used = Self::read_u64_file(&card_path.join("mem_info_gtt_used")).unwrap_or(0);
                let busy = Self::read_u64_file(&card_path.join("gpu_busy_percent")).map(|v| v as u32);
                let temp_c = self
                    .amd_hwmon_temp
                    .as_deref()
                    .and_then(Self::read_u64_file)
                    .map(|m| ((m + 500) / 1000) as u32);
                let (name, short_name) = self.detect_amd_gpu_name(&card_path);

                return GpuStats {
                    available: true,
                    vendor: "AMD".to_string(),
                    name,
                    short_name,
                    vram_total,
                    vram_used,
                    gtt_total,
                    gtt_used,
                    busy_percent: busy,
                    temp_c,
                };
            }
        }

        // 2. NVIDIA fallback via nvidia-smi
        if self.has_nvidia_smi {
            if let Ok(out) = Command::new("nvidia-smi")
                .args([
                    "--query-gpu=name,memory.total,memory.used,utilization.gpu,temperature.gpu",
                    "--format=csv,noheader,nounits",
                ])
                .output()
            {
                if out.status.success() {
                    let s = String::from_utf8_lossy(&out.stdout);
                    if let Some(first) = s.lines().next() {
                        let parts: Vec<&str> = first.split(',').map(|p| p.trim()).collect();
                        if parts.len() >= 3 {
                            let name = parts[0].to_string();
                            let short_name = name.replace("NVIDIA GeForce ", "");
                            let total = (parts[1].parse::<f64>().unwrap_or(0.0) * 1024.0 * 1024.0) as u64;
                            let used = (parts[2].parse::<f64>().unwrap_or(0.0) * 1024.0 * 1024.0) as u64;
                            let busy = parts.get(3).and_then(|v| v.parse::<u32>().ok());
                            let temp = parts.get(4).and_then(|v| v.parse::<u32>().ok());
                            return GpuStats {
                                available: true,
                                vendor: "NVIDIA".to_string(),
                                name,
                                short_name,
                                vram_total: total,
                                vram_used: used,
                                gtt_total: 0,
                                gtt_used: 0,
                                busy_percent: busy,
                                temp_c: temp,
                            };
                        }
                    }
                }
            }
        }

        GpuStats {
            available: false,
            vendor: "None".to_string(),
            name: "No dedicated GPU detected".to_string(),
            short_name: "CPU Only".to_string(),
            ..Default::default()
        }
    }

    fn scan_amd_fdinfo(&self) -> HashMap<i32, (u64, u64)> {
        let mut result = HashMap::new();
        let Ok(proc_entries) = fs::read_dir("/proc") else {
            return result;
        };

        for entry in proc_entries.flatten() {
            let fname = entry.file_name();
            let Some(pid) = fname.to_string_lossy().parse::<i32>().ok() else {
                continue;
            };
            let fdinfo_dir = entry.path().join("fdinfo");
            let Ok(fds) = fs::read_dir(&fdinfo_dir) else {
                continue;
            };

            let mut clients: HashMap<String, (u64, u64)> = HashMap::new();
            let mut anon_id = 0u32;

            for fd_entry in fds.flatten() {
                let Ok(content) = fs::read_to_string(fd_entry.path()) else {
                    continue;
                };
                if !content.contains("drm-memory-vram") && !content.contains("drm-resident-vram") {
                    continue;
                }

                let mut client_id: Option<String> = None;
                let mut res_vram: Option<u64> = None;
                let mut mem_vram: u64 = 0;
                let mut res_gtt: Option<u64> = None;
                let mut mem_gtt: u64 = 0;

                for line in content.lines() {
                    let Some((k, v)) = line.split_once(':') else {
                        continue;
                    };
                    match k.trim() {
                        "drm-client-id" => client_id = Some(v.trim().to_string()),
                        "drm-resident-vram" => res_vram = Some(parse_size_to_bytes(v)),
                        "drm-memory-vram" => mem_vram = parse_size_to_bytes(v),
                        "drm-resident-gtt" => res_gtt = Some(parse_size_to_bytes(v)),
                        "drm-memory-gtt" => mem_gtt = parse_size_to_bytes(v),
                        _ => {}
                    }
                }

                let vram = res_vram.unwrap_or(mem_vram);
                let gtt = res_gtt.unwrap_or(mem_gtt);
                if vram == 0 && gtt == 0 {
                    continue;
                }
                let key = client_id.unwrap_or_else(|| {
                    anon_id += 1;
                    format!("_a{anon_id}")
                });
                let entry_val = clients.entry(key).or_insert((0, 0));
                entry_val.0 = entry_val.0.max(vram);
                entry_val.1 = entry_val.1.max(gtt);
            }

            if !clients.is_empty() {
                let sum_v: u64 = clients.values().map(|(v, _)| *v).sum();
                let sum_g: u64 = clients.values().map(|(_, g)| *g).sum();
                result.insert(pid, (sum_v, sum_g));
            }
        }
        result
    }

    fn scan_amd_kfd(&self) -> HashMap<i32, u64> {
        let mut result = HashMap::new();
        let Ok(entries) = fs::read_dir("/sys/class/kfd/kfd/proc") else {
            return result;
        };
        for entry in entries.flatten() {
            let Some(pid) = entry.file_name().to_string_lossy().parse::<i32>().ok() else {
                continue;
            };
            let mut total = 0u64;
            if let Ok(sub) = fs::read_dir(entry.path()) {
                for f in sub.flatten() {
                    if f.file_name().to_string_lossy().starts_with("vram_") {
                        if let Some(v) = Self::read_u64_file(&f.path()) {
                            total = total.saturating_add(v);
                        }
                    }
                }
            }
            if total > 0 {
                result.insert(pid, total);
            }
        }
        result
    }

    fn scan_nvidia_procs(&self) -> HashMap<i32, u64> {
        let mut map = HashMap::new();
        if !self.has_nvidia_smi {
            return map;
        }
        if let Ok(out) = Command::new("nvidia-smi")
            .args(["--query-compute-apps=pid,used_gpu_memory", "--format=csv,noheader,nounits"])
            .output()
        {
            if out.status.success() {
                for line in String::from_utf8_lossy(&out.stdout).lines() {
                    let parts: Vec<&str> = line.split(',').map(|s| s.trim()).collect();
                    if parts.len() >= 2 {
                        if let Ok(pid) = parts[0].parse::<i32>() {
                            let bytes = (parts[1].parse::<f64>().unwrap_or(0.0) * 1024.0 * 1024.0) as u64;
                            *map.entry(pid).or_insert(0) += bytes;
                        }
                    }
                }
            }
        }
        map
    }

    fn read_proc_rss_and_state(&self, pid: i32) -> (u64, char) {
        let rss = fs::read_to_string(format!("/proc/{pid}/statm"))
            .ok()
            .and_then(|s| s.split_whitespace().nth(1)?.parse::<u64>().ok())
            .map(|pages| pages.saturating_mul(self.page_size))
            .unwrap_or(0);

        let state = fs::read_to_string(format!("/proc/{pid}/stat"))
            .ok()
            .and_then(|s| {
                let after = s.rsplit_once(')')?.1;
                after.split_whitespace().next()?.chars().next()
            })
            .unwrap_or('?');

        (rss, state)
    }

    fn classify_process(
        &self,
        pid: i32,
        name: &str,
        cmdline: &str,
        cwd: &str,
        vram: u64,
        gtt: u64,
    ) -> (bool, String, String, bool) {
        let low_name = name.to_ascii_lowercase();
        let low_cmd = cmdline.to_ascii_lowercase();
        let low_cwd = cwd.to_ascii_lowercase();
        let exe_base = low_cmd
            .split_whitespace()
            .next()
            .and_then(|tok| tok.rsplit('/').next())
            .unwrap_or(&low_name);

        let is_protected = pid <= 2
            || pid == self.own_pid
            || PROTECTED_PROCESS_NAMES.contains(&low_name.as_str())
            || PROTECTED_PROCESS_NAMES.contains(&exe_base)
            || PROTECTED_PREFIXES.iter().any(|p| low_name.starts_with(p) || exe_base.starts_with(p))
            || low_cmd.contains("ai-memory-cleaner");

        if low_cmd.contains("comfyui") || low_cwd.contains("comfyui") {
            if low_name.contains("brave") || low_name.contains("chrom") {
                return (true, "ComfyUI Window".into(), "ComfyUI (Window)".into(), false);
            }
            return (true, "ComfyUI".into(), "ComfyUI Server".into(), false);
        }

        for &(pattern, tag) in AI_CMD_PATTERNS {
            if low_cmd.contains(pattern) || low_name.contains(pattern) {
                let display = if !low_name.contains(&tag.to_ascii_lowercase())
                    && low_name != "python"
                    && low_name != "python3"
                {
                    format!("{tag} ({name})")
                } else {
                    tag.to_string()
                };
                return (true, tag.to_string(), display, is_protected);
            }
        }

        if low_name.starts_with("python") && vram.saturating_add(gtt) >= 128 * 1024 * 1024 {
            return (true, "Python AI".into(), format!("Python GPU ({name})"), is_protected);
        }

        (false, String::new(), name.to_string(), is_protected)
    }

    pub fn get_processes(&self) -> Vec<ProcessMemInfo> {
        let fdinfo = self.scan_amd_fdinfo();
        let kfd = self.scan_amd_kfd();
        let nv = if self.amd_card_path.is_none() {
            self.scan_nvidia_procs()
        } else {
            HashMap::new()
        };

        let mut gpu_pids: HashSet<i32> = HashSet::new();
        gpu_pids.extend(fdinfo.keys().copied());
        gpu_pids.extend(kfd.keys().copied());
        gpu_pids.extend(nv.keys().copied());

        let mut list = Vec::new();
        let Ok(entries) = fs::read_dir("/proc") else {
            return list;
        };

        for entry in entries.flatten() {
            let Some(pid) = entry.file_name().to_string_lossy().parse::<i32>().ok() else {
                continue;
            };
            let proc_path = entry.path();
            let Ok(name_raw) = fs::read_to_string(proc_path.join("comm")) else {
                continue;
            };
            let name = name_raw.trim().to_string();
            let cmdline = fs::read(proc_path.join("cmdline"))
                .ok()
                .map(|bytes| {
                    bytes
                        .split(|&b| b == 0)
                        .filter(|s| !s.is_empty())
                        .map(|s| String::from_utf8_lossy(s).into_owned())
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| name.clone());

            let (fd_vram, fd_gtt) = fdinfo.get(&pid).copied().unwrap_or((0, 0));
            let kfd_vram = kfd.get(&pid).copied().unwrap_or(0);
            let nv_vram = nv.get(&pid).copied().unwrap_or(0);
            let vram = fd_vram.max(kfd_vram).max(nv_vram);
            let gtt = fd_gtt;

            let cwd = if gpu_pids.contains(&pid) || name.starts_with("python") {
                fs::read_link(proc_path.join("cwd"))
                    .ok()
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_default()
            } else {
                String::new()
            };

            let (is_ai, ai_tag, display_name, is_protected) =
                self.classify_process(pid, &name, &cmdline, &cwd, vram, gtt);

            if !is_ai && vram < 1024 * 1024 && gtt < 1024 * 1024 {
                continue;
            }

            let (ram_bytes, state) = self.read_proc_rss_and_state(pid);
            if matches!(state, 'Z' | 'X' | 'x') {
                continue;
            }

            list.push(ProcessMemInfo {
                pid,
                display_name,
                cmdline,
                vram_bytes: vram,
                gtt_bytes: gtt,
                ram_bytes,
                is_ai,
                ai_tag,
                is_protected,
                state,
            });
        }

        list.sort_by(|a, b| {
            let a_prio = u8::from(a.is_ai && !a.is_protected);
            let b_prio = u8::from(b.is_ai && !b.is_protected);
            b_prio
                .cmp(&a_prio)
                .then_with(|| b.vram_bytes.cmp(&a.vram_bytes))
                .then_with(|| b.gtt_bytes.cmp(&a.gtt_bytes))
                .then_with(|| b.ram_bytes.cmp(&a.ram_bytes))
        });

        list
    }

    fn comfy_app_script_path() -> Option<PathBuf> {
        let home = std::env::var("HOME").ok()?;
        let p = PathBuf::from(home).join("ComfyUI/comfyui_app.sh");
        if p.is_file() {
            Some(p)
        } else {
            None
        }
    }

    fn detect_comfy_ports(procs: &[ProcessMemInfo]) -> Vec<u16> {
        let mut ports = vec![8188u16];
        for p in procs {
            if p.ai_tag == "ComfyUI" && p.display_name == "ComfyUI Server" {
                let tokens: Vec<&str> = p.cmdline.split_whitespace().collect();
                for (i, tok) in tokens.iter().enumerate() {
                    let parsed = if let Some(v) = tok.strip_prefix("--port=") {
                        v.parse::<u16>().ok()
                    } else if *tok == "--port" {
                        tokens.get(i + 1).and_then(|v| v.parse::<u16>().ok())
                    } else {
                        None
                    };
                    if let Some(port) = parsed {
                        if !ports.contains(&port) {
                            ports.insert(0, port);
                        }
                    }
                }
            }
        }
        ports
    }

    fn probe_comfyui(&self, procs: &[ProcessMemInfo]) -> AiServiceStatus {
        let has_script = Self::comfy_app_script_path().is_some();
        let pids: Vec<i32> = procs
            .iter()
            .filter(|p| p.ai_tag == "ComfyUI" && p.display_name == "ComfyUI Server")
            .map(|p| p.pid)
            .collect();

        for port in Self::detect_comfy_ports(procs) {
            let base = format!("http://127.0.0.1:{port}");
            if let Ok(resp) = http_local::get_json(&format!("{base}/system_stats"), 350) {
                if resp.status == 200 {
                    let mut vram_reported = 0u64;
                    if let Ok(val) = serde_json::from_str::<Value>(&resp.body) {
                        if let Some(dev) = val.get("devices").and_then(|d| d.as_array()).and_then(|a| a.first()) {
                            let tot = dev.get("vram_total").and_then(|x| x.as_u64()).unwrap_or(0);
                            let free = dev.get("vram_free").and_then(|x| x.as_u64()).unwrap_or(0);
                            vram_reported = tot.saturating_sub(free);
                        }
                    }

                    let mut busy = false;
                    let mut q_run = 0usize;
                    let mut q_pend = 0usize;
                    if let Ok(qresp) = http_local::get_json(&format!("{base}/queue"), 300) {
                        if qresp.status == 200 {
                            if let Ok(qv) = serde_json::from_str::<Value>(&qresp.body) {
                                q_run = qv.get("queue_running").and_then(|x| x.as_array()).map(|a| a.len()).unwrap_or(0);
                                q_pend = qv.get("queue_pending").and_then(|x| x.as_array()).map(|a| a.len()).unwrap_or(0);
                                busy = q_run + q_pend > 0;
                            }
                        }
                    }

                    let mut summary = if busy {
                        format!("Generating ({q_run} active, {q_pend} queued) on :{port}")
                    } else {
                        format!("Running on :{port} · Idle")
                    };
                    if vram_reported > 0 {
                        summary.push_str(&format!(" · {} VRAM", format_bytes(vram_reported)));
                    }

                    return AiServiceStatus {
                        service_id: "comfyui".into(),
                        name: "ComfyUI".into(),
                        url: base,
                        running: true,
                        busy,
                        summary,
                        loaded_models: Vec::new(),
                        vram_reported,
                        can_unload: true,
                        can_stop: !pids.is_empty() || has_script,
                        can_restart: has_script,
                        pids,
                    };
                }
            }
        }

        if !pids.is_empty() {
            return AiServiceStatus {
                service_id: "comfyui".into(),
                name: "ComfyUI".into(),
                url: "http://127.0.0.1:8188".into(),
                running: true,
                busy: false,
                summary: format!("Process running (PID {}, API warming up)", pids[0]),
                loaded_models: Vec::new(),
                vram_reported: 0,
                can_unload: false,
                can_stop: true,
                can_restart: has_script,
                pids,
            };
        }

        AiServiceStatus {
            service_id: "comfyui".into(),
            name: "ComfyUI".into(),
            url: "http://127.0.0.1:8188".into(),
            running: false,
            busy: false,
            summary: "Not running".into(),
            loaded_models: Vec::new(),
            vram_reported: 0,
            can_unload: false,
            can_stop: false,
            can_restart: false,
            pids: Vec::new(),
        }
    }

    fn probe_ollama(&self, procs: &[ProcessMemInfo]) -> AiServiceStatus {
        let base = "http://127.0.0.1:11434";
        let pids: Vec<i32> = procs
            .iter()
            .filter(|p| p.ai_tag == "Ollama")
            .map(|p| p.pid)
            .collect();

        if let Ok(resp) = http_local::get_json(&format!("{base}/api/ps"), 350) {
            if resp.status == 200 {
                let mut names = Vec::new();
                let mut vram_total = 0u64;
                if let Ok(val) = serde_json::from_str::<Value>(&resp.body) {
                    if let Some(arr) = val.get("models").and_then(|m| m.as_array()) {
                        for item in arr {
                            let name = item
                                .get("name")
                                .or_else(|| item.get("model"))
                                .and_then(|x| x.as_str())
                                .unwrap_or("unknown")
                                .to_string();
                            vram_total = vram_total
                                .saturating_add(item.get("size_vram").and_then(|x| x.as_u64()).unwrap_or(0));
                            names.push(name);
                        }
                    }
                }

                let summary = if names.is_empty() {
                    "Running on :11434 · No models loaded".to_string()
                } else {
                    let preview = if names.len() <= 2 {
                        names.join(", ")
                    } else {
                        format!("{}, {} (+{})", names[0], names[1], names.len() - 2)
                    };
                    if vram_total > 0 {
                        format!("{} loaded: {} ({})", names.len(), preview, format_bytes(vram_total))
                    } else {
                        format!("{} loaded: {}", names.len(), preview)
                    }
                };

                return AiServiceStatus {
                    service_id: "ollama".into(),
                    name: "Ollama".into(),
                    url: base.into(),
                    running: true,
                    busy: false,
                    summary,
                    can_unload: !names.is_empty(),
                    loaded_models: names,
                    vram_reported: vram_total,
                    can_stop: !pids.is_empty(),
                    can_restart: false,
                    pids,
                };
            }
        }

        AiServiceStatus {
            service_id: "ollama".into(),
            name: "Ollama".into(),
            url: base.into(),
            running: false,
            busy: false,
            summary: "Not running".into(),
            loaded_models: Vec::new(),
            vram_reported: 0,
            can_unload: false,
            can_stop: false,
            can_restart: false,
            pids,
        }
    }

    fn probe_a1111(&self, procs: &[ProcessMemInfo]) -> Option<AiServiceStatus> {
        let base = "http://127.0.0.1:7860";
        let resp = http_local::get_json(&format!("{base}/sdapi/v1/memory"), 250).ok()?;
        if resp.status != 200 {
            return None;
        }
        let pids: Vec<i32> = procs
            .iter()
            .filter(|p| matches!(p.ai_tag.as_str(), "A1111 / Forge" | "SD Forge" | "A1111 WebUI" | "SD.Next"))
            .map(|p| p.pid)
            .collect();

        Some(AiServiceStatus {
            service_id: "a1111".into(),
            name: "A1111 / Forge WebUI".into(),
            url: base.into(),
            running: true,
            busy: false,
            summary: "Running on :7860".into(),
            loaded_models: Vec::new(),
            vram_reported: 0,
            can_unload: true,
            can_stop: !pids.is_empty(),
            can_restart: false,
            pids,
        })
    }

    fn probe_lmstudio(&self, procs: &[ProcessMemInfo]) -> Option<AiServiceStatus> {
        let base = "http://127.0.0.1:1234";
        let resp = http_local::get_json(&format!("{base}/v1/models"), 250).ok()?;
        if resp.status != 200 {
            return None;
        }
        let mut models = Vec::new();
        if let Ok(v) = serde_json::from_str::<Value>(&resp.body) {
            if let Some(arr) = v.get("data").and_then(|d| d.as_array()) {
                for m in arr {
                    if let Some(id) = m.get("id").and_then(|x| x.as_str()) {
                        models.push(id.to_string());
                    }
                }
            }
        }
        let pids: Vec<i32> = procs
            .iter()
            .filter(|p| p.ai_tag == "LM Studio")
            .map(|p| p.pid)
            .collect();
        let summary = if models.is_empty() {
            "Running on :1234".to_string()
        } else {
            format!("Running on :1234 · {} model(s)", models.len())
        };

        Some(AiServiceStatus {
            service_id: "lmstudio".into(),
            name: "LM Studio".into(),
            url: base.into(),
            running: true,
            busy: false,
            summary,
            loaded_models: models,
            vram_reported: 0,
            can_unload: self.has_lms,
            can_stop: !pids.is_empty(),
            can_restart: false,
            pids,
        })
    }

    /// Ultra-fast snapshot for 1Hz live telemetry (skips full /proc fdinfo scan if `include_details` is false).
    pub fn get_snapshot(&mut self, include_details: bool) -> SystemSnapshot {
        let ram = self.get_ram_stats();
        let gpu = self.get_gpu_stats();
        let cpu_percent = self.read_cpu_percent();
        let processes = if include_details {
            self.get_processes()
        } else {
            Vec::new()
        };

        let mut services = Vec::new();
        if include_details {
            services.push(self.probe_comfyui(&processes));
            services.push(self.probe_ollama(&processes));
            if let Some(s) = self.probe_a1111(&processes) {
                services.push(s);
            }
            if let Some(s) = self.probe_lmstudio(&processes) {
                services.push(s);
            }
        }

        SystemSnapshot {
            ram,
            gpu,
            cpu_percent,
            services,
            processes,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_size() {
        assert_eq!(parse_size_to_bytes("684348 KiB"), 684348 * 1024);
        assert_eq!(parse_size_to_bytes("2 MiB"), 2 * 1024 * 1024);
        assert_eq!(parse_size_to_bytes("0"), 0);
    }

    #[test]
    fn test_format_bytes() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(1024 * 1024 * 1024), "1.0 GiB");
        assert_eq!(format_bytes_short(1536 * 1024 * 1024), "1.5G");
    }

    #[test]
    fn test_process_classification_and_desktop_protection() {
        let mon = SystemMonitor::new();
        // Desktop compositor MUST always be protected
        let (is_ai, _, _, prot) = mon.classify_process(1914, "gnome-shell", "/usr/bin/gnome-shell", "/", 700_000_000, 30_000_000);
        assert!(!is_ai);
        assert!(prot, "gnome-shell must ALWAYS be protected from Stop!");

        let (_, _, _, prot_xw) = mon.classify_process(2309, "Xwayland", "/usr/bin/Xwayland :0", "/", 90_000_000, 0);
        assert!(prot_xw, "Xwayland must ALWAYS be protected!");

        // 15-char Linux /proc/<pid>/comm truncation protection (e.g. xdg-desktop-portal -> xdg-desktop-por)
        let (_, _, _, prot_portal) = mon.classify_process(2400, "xdg-desktop-por", "/usr/libexec/xdg-desktop-portal-gnome", "/", 50_000_000, 0);
        assert!(prot_portal, "15-char truncated xdg-desktop-portal must ALWAYS be protected!");

        // ComfyUI server detected by cwd even if command is plain `python3 main.py`
        let (ai_c, tag_c, disp_c, prot_c) = mon.classify_process(9999, "python3", "python3 main.py --port 8189", "/home/user/ComfyUI", 12_000_000_000, 2_000_000_000);
        assert!(ai_c);
        assert_eq!(tag_c, "ComfyUI");
        assert_eq!(disp_c, "ComfyUI Server");
        assert!(!prot_c);

        // ComfyUI Brave window distinguished from ComfyUI server
        let (ai_w, tag_w, disp_w, _) = mon.classify_process(9998, "brave", "brave-browser --app=http://127.0.0.1:8188 --user-data-dir=/home/user/.config/comfyui-app", "/home/user", 80_000_000, 0);
        assert!(ai_w);
        assert_eq!(tag_w, "ComfyUI Window");
        assert_eq!(disp_w, "ComfyUI (Window)");

        // Generic PyTorch/Python worker holding >128 MiB VRAM is flagged as AI
        let (ai_p, tag_p, _, _) = mon.classify_process(9997, "python3", "python3 run_inference.py", "/tmp", 4_000_000_000, 0);
        assert!(ai_p);
        assert_eq!(tag_p, "Python AI");
    }

    #[test]
    fn test_custom_comfyui_port_detection() {
        let procs = vec![ProcessMemInfo {
            pid: 5555,
            display_name: "ComfyUI Server".into(),
            cmdline: "python3 main.py --listen 0.0.0.0 --port 8199".into(),
            vram_bytes: 0,
            gtt_bytes: 0,
            ram_bytes: 0,
            is_ai: true,
            ai_tag: "ComfyUI".into(),
            is_protected: false,
            state: 'S',
        }];
        let ports = SystemMonitor::detect_comfy_ports(&procs);
        assert_eq!(ports[0], 8199);
        assert!(ports.contains(&8188));
    }

    #[test]
    fn test_live_system_telemetry_sanity() {
        let mut mon = SystemMonitor::new();
        let snap = mon.get_snapshot(true);
        assert!(snap.ram.total > 1024 * 1024 * 1024, "Expected >1 GiB RAM");
        assert!(snap.ram.available <= snap.ram.total);
        // Ensure our own process is never exposed as killable if listed
        for p in &snap.processes {
            if p.pid == std::process::id() as i32 {
                assert!(p.is_protected);
            }
        }
    }
}
