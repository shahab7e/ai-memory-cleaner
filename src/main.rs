//! AI Memory Cleaner — fast, low-memory CleanMyMac-inspired utility for Zorin OS.

mod cleaner;
mod http_local;
mod ipc;
mod junk;
mod monitor;
mod style;
mod tray;
mod ui;
mod widgets;

use monitor::{format_bytes, SystemMonitor};
use ui::LaunchOptions;

fn print_help() {
    println!(
        r#"AI Memory Cleaner v1.0.0 — Fast Rust RAM, VRAM, AI Model & Junk Cleaner for Zorin OS

USAGE:
  ai-memory-cleaner               Launch the full CleanMyMac-inspired GUI + Zorin Panel Monitor
  ai-memory-cleaner --mini        Launch in Compact Mini Monitor HUD mode
  ai-memory-cleaner --tray        Start directly in the Zorin panel (real-time monitor)
  ai-memory-cleaner --no-tray     Launch GUI without panel tray indicator

CLI ACTIONS (great for terminal or Zorin Keyboard Shortcuts):
  ai-memory-cleaner --status      Print live VRAM, GTT, RAM, Cache, AI services & junk summary
  ai-memory-cleaner --dump        Gracefully unload models from ComfyUI, Ollama, A1111 & LM Studio
  ai-memory-cleaner --clear-cache Flush Linux kernel RAM caches (uses pkexec/sudo)
  ai-memory-cleaner --clean-junk  Clean safe user caches & temp files (never touches personal files)
  ai-memory-cleaner --full        Dump AI models + Clear Linux RAM caches
  ai-memory-cleaner --help        Show this help message"#
    );
}

fn run_cli_status() {
    let mut mon = SystemMonitor::new();
    std::thread::sleep(std::time::Duration::from_millis(80));
    let snap = mon.get_snapshot(true);
    let report = junk::scan_junk();

    println!("=== AI Memory Cleaner Status ===");
    if snap.gpu.available {
        print!(
            "GPU   : {} ({})\nVRAM  : {} / {} ({:.1}%)",
            snap.gpu.name,
            snap.gpu.vendor,
            format_bytes(snap.gpu.vram_used),
            format_bytes(snap.gpu.vram_total),
            snap.gpu.vram_percent()
        );
        if let Some(load) = snap.gpu.busy_percent {
            print!(" · Load {load}%");
        }
        if let Some(temp) = snap.gpu.temp_c {
            print!(" · {temp}°C");
        }
        println!();
        if snap.gpu.gtt_total > 0 {
            println!(
                "GTT   : {} / {} ({:.1}%)",
                format_bytes(snap.gpu.gtt_used),
                format_bytes(snap.gpu.gtt_total),
                snap.gpu.gtt_percent()
            );
        }
    } else {
        println!("GPU   : No dedicated GPU detected");
    }

    println!(
        "RAM   : {} / {} ({:.1}%) · Cache {} · Available {}",
        format_bytes(snap.ram.used),
        format_bytes(snap.ram.total),
        snap.ram.used_percent(),
        format_bytes(snap.ram.reclaimable_cache()),
        format_bytes(snap.ram.available)
    );
    println!(
        "Swap  : {} / {} ({:.1}%)",
        format_bytes(snap.ram.swap_used),
        format_bytes(snap.ram.swap_total),
        snap.ram.swap_percent()
    );
    println!("CPU   : {:.1}%", snap.cpu_percent);
    println!("AI Services:");
    for svc in &snap.services {
        println!("  - {:18} : {}", svc.name, svc.summary);
    }
    println!(
        "System Junk: {} across {} files",
        format_bytes(report.total_bytes),
        report.total_files
    );
    for cat in &report.categories {
        if cat.bytes > 0 {
            println!("  - {:32} : {}", cat.title, format_bytes(cat.bytes));
        }
    }
}

fn print_result(res: &cleaner::ActionResult) {
    let delta = res.format_delta();
    if delta.is_empty() {
        println!("{}", res.title);
    } else {
        println!("{} — {}", res.title, delta);
    }
    for d in &res.details {
        println!("  • {d}");
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();

    if args.iter().any(|a| a == "-h" || a == "--help") {
        print_help();
        return;
    }

    if args.iter().any(|a| a == "--status") {
        run_cli_status();
        return;
    }

    if args.iter().any(|a| a == "--dump") {
        let res = cleaner::dump_all_ai_models(None);
        print_result(&res);
        std::process::exit(if res.ok { 0 } else { 1 });
    }

    if args.iter().any(|a| a == "--clear-cache") {
        let include_swap = args.iter().any(|a| a == "--swap");
        let res = cleaner::clear_ram_cache(include_swap);
        print_result(&res);
        std::process::exit(if res.ok { 0 } else { 1 });
    }

    if args.iter().any(|a| a == "--clean-junk") {
        let report = junk::scan_junk();
        let defaults: Vec<junk::JunkKind> = report
            .categories
            .iter()
            .filter(|c| c.selected_default)
            .map(|c| c.kind.clone())
            .collect();
        let res = junk::clean_selected_junk(&report.categories, &defaults);
        print_result(&res);
        std::process::exit(if res.ok { 0 } else { 1 });
    }

    if args.iter().any(|a| a == "--full") {
        let include_swap = args.iter().any(|a| a == "--swap");
        let res = cleaner::full_cleanup(include_swap);
        print_result(&res);
        std::process::exit(if res.ok { 0 } else { 1 });
    }

    let opts = LaunchOptions {
        start_mini: args.iter().any(|a| a == "--mini"),
        start_in_tray: args.iter().any(|a| a == "--tray"),
        enable_tray: !args.iter().any(|a| a == "--no-tray"),
    };

    // Single-instance check: raise existing window if already running (unless --no-tray test mode)
    if opts.enable_tray {
        let cmd = if opts.start_mini {
            "mini"
        } else if opts.start_in_tray {
            "tray"
        } else {
            "show"
        };
        if ipc::try_activate_existing(cmd) {
            return;
        }
    }

    ui::run_gui(opts);
}
