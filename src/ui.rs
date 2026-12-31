//! CleanMyMac-inspired GTK3 + Cairo desktop UI with 5 modules:
//! Smart Clean, Live Monitor, AI Models, System Junk, and Processes —
//! plus Compact Mini Monitor HUD mode and Zorin Panel Tray integration.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::Duration;

use gtk::gdk;
use gtk::glib;
use gtk::prelude::*;

use crate::cleaner::{self, ActionResult};
use crate::ipc::{self, IpcCommand};
use crate::junk::{self, JunkCategory, JunkKind, JunkScanReport};
use crate::monitor::{format_bytes, format_bytes_short, AiServiceStatus, ProcessMemInfo, SystemMonitor, SystemSnapshot};
use crate::style::APP_CSS;
use crate::tray::{PanelTray, TrayCommand};
use crate::widgets::{HeroMemoryOrb, MiniRingGauge, RealtimeSparklineChart};

#[derive(Debug, Clone)]
pub struct LaunchOptions {
    pub start_mini: bool,
    pub start_in_tray: bool,
    pub enable_tray: bool,
}

enum WorkerEvent {
    Snapshot(SystemSnapshot),
    JunkScanned(JunkScanReport),
    ActionFinished(ActionResult),
}

fn add_class(w: &impl WidgetExt, cls: &str) {
    w.style_context().add_class(cls);
}

fn remove_class(w: &impl WidgetExt, cls: &str) {
    w.style_context().remove_class(cls);
}

fn set_bar_pressure(bar: &gtk::ProgressBar, pct: f64, base_cls: &str) {
    let ctx = bar.style_context();
    for c in ["bar-vram", "bar-ram", "bar-gtt", "bar-warn", "bar-hot"] {
        ctx.remove_class(c);
    }
    if pct >= 85.0 {
        ctx.add_class("bar-hot");
    } else if pct >= 68.0 {
        ctx.add_class("bar-warn");
    } else {
        ctx.add_class(base_cls);
    }
    bar.set_fraction((pct / 100.0).clamp(0.0, 1.0));
}

fn set_pill_style(lbl: &gtk::Label, cls: &str) {
    let ctx = lbl.style_context();
    for c in ["pill-green", "pill-amber", "pill-rose", "pill-purple", "pill-cyan", "pill-muted"] {
        ctx.remove_class(c);
    }
    ctx.add_class(cls);
}

fn make_card(spacing: i32) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Vertical, spacing);
    add_class(&b, "cmm-card");
    b
}

fn make_nav_button(title: &str, icon_name: &str, badge_cls: &str) -> (gtk::Button, gtk::Label) {
    let btn = gtk::Button::new();
    add_class(&btn, "cmm-nav-btn");
    btn.set_relief(gtk::ReliefStyle::None);

    let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    let badge = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    badge.set_halign(gtk::Align::Center);
    badge.set_valign(gtk::Align::Center);
    add_class(&badge, "cmm-icon-badge");
    add_class(&badge, badge_cls);

    let icon = gtk::Image::from_icon_name(Some(icon_name), gtk::IconSize::SmallToolbar);
    icon.set_halign(gtk::Align::Center);
    icon.set_valign(gtk::Align::Center);
    icon.set_hexpand(true);
    badge.pack_start(&icon, true, true, 0);

    let lbl = gtk::Label::new(Some(title));
    lbl.set_xalign(0.0);
    lbl.set_hexpand(true);

    let count = gtk::Label::new(None);
    add_class(&count, "cmm-nav-count");
    count.set_no_show_all(true);
    count.hide();

    row.pack_start(&badge, false, false, 0);
    row.pack_start(&lbl, true, true, 0);
    row.pack_end(&count, false, false, 0);
    btn.add(&row);

    (btn, count)
}

struct AppUi {
    window: gtk::Window,
    header_bar: gtk::HeaderBar,
    root_stack: gtk::Stack,
    content_stack: gtk::Stack,

    // Mode buttons
    mini_toggle_btn: gtk::Button,
    pause_btn: gtk::Button,
    mini_mode: RefCell<bool>,
    live_enabled: Arc<AtomicBool>,
    force_detail_refresh: Arc<AtomicBool>,
    busy: RefCell<bool>,
    show_desktop_procs: RefCell<bool>,
    notified_tray_hide: RefCell<bool>,

    // Sidebar nav & live footer
    nav_buttons: Vec<(String, gtk::Button)>,
    nav_models_count: gtk::Label,
    nav_junk_count: gtk::Label,
    nav_procs_count: gtk::Label,
    side_vram_val: gtk::Label,
    side_vram_bar: gtk::ProgressBar,
    side_ram_val: gtk::Label,
    side_ram_bar: gtk::ProgressBar,
    side_meta_lbl: gtk::Label,

    // Banner
    banner_box: gtk::Box,
    banner_title: gtk::Label,
    banner_sub: gtk::Label,

    // Smart Clean page
    hero_orb: HeroMemoryOrb,
    tile_vram_val: gtk::Label,
    tile_vram_sub: gtk::Label,
    tile_vram_bar: gtk::ProgressBar,
    tile_ram_val: gtk::Label,
    tile_ram_sub: gtk::Label,
    tile_ram_bar: gtk::ProgressBar,
    tile_ai_val: gtk::Label,
    tile_ai_sub: gtk::Label,
    tile_junk_val: gtk::Label,
    tile_junk_sub: gtk::Label,
    hero_smart_btn: gtk::Button,
    hero_dump_btn: gtk::Button,
    hero_ram_btn: gtk::Button,
    hero_junk_btn: gtk::Button,

    // Live Monitor page
    mon_live_dot: gtk::Label,
    mon_vram_val: gtk::Label,
    mon_vram_peak: gtk::Label,
    mon_gpu_pill: gtk::Label,
    mon_vram_chart: RealtimeSparklineChart,
    mon_gtt_lbl: gtk::Label,
    mon_gtt_bar: gtk::ProgressBar,
    mon_ram_val: gtk::Label,
    mon_cache_pill: gtk::Label,
    mon_swap_pill: gtk::Label,
    mon_clear_swap_btn: gtk::Button,
    mon_ram_chart: RealtimeSparklineChart,
    stat_vram_free: gtk::Label,
    stat_ram_cache: gtk::Label,
    stat_gpu_load: gtk::Label,
    stat_cpu_load: gtk::Label,

    // AI Models page
    models_list_box: gtk::Box,
    models_dump_all_btn: gtk::Button,

    // System Junk page
    junk_total_lbl: gtk::Label,
    junk_list_box: gtk::Box,
    junk_clean_btn: gtk::Button,
    junk_rescan_btn: gtk::Button,
    junk_report: RefCell<JunkScanReport>,
    junk_selected: RefCell<Vec<JunkKind>>,

    // Processes page
    procs_scroll: gtk::ScrolledWindow,
    procs_list_box: gtk::Box,
    procs_count_lbl: gtk::Label,

    // Mini Monitor HUD page
    mini_status_lbl: gtk::Label,
    mini_vram_ring: MiniRingGauge,
    mini_ram_ring: MiniRingGauge,
    mini_spark: RealtimeSparklineChart,
    mini_sub_lbl: gtk::Label,
    mini_smart_btn: gtk::Button,
    mini_dump_btn: gtk::Button,
    mini_ram_btn: gtk::Button,

    // Cached latest detailed data & change-detection fingerprints (prevents UI flicker & lost clicks!)
    last_services: RefCell<Vec<AiServiceStatus>>,
    last_services_fp: RefCell<String>,
    last_processes: RefCell<Vec<ProcessMemInfo>>,
    last_procs_fp: RefCell<String>,
    tx_events: mpsc::Sender<WorkerEvent>,
}

pub fn run_gui(opts: LaunchOptions) {
    if let Err(e) = gtk::init() {
        eprintln!("Failed to initialize GTK3: {e}");
        std::process::exit(1);
    }

    // Load CleanMyMac Velvet Twilight CSS
    let provider = gtk::CssProvider::new();
    if let Err(e) = provider.load_from_data(APP_CSS.as_bytes()) {
        eprintln!("CSS warning: {e}");
    }
    if let Some(screen) = gdk::Screen::default() {
        gtk::StyleContext::add_provider_for_screen(
            &screen,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }

    // Prefer dark GTK theme so standard widgets/dialogs match the twilight canvas
    if let Some(settings) = gtk::Settings::default() {
        settings.set_gtk_application_prefer_dark_theme(true);
    }

    let (tx_events, rx_events) = mpsc::channel::<WorkerEvent>();
    let (tx_tray, rx_tray) = mpsc::channel::<TrayCommand>();
    let (tx_ipc, rx_ipc) = mpsc::channel::<IpcCommand>();
    let ipc_socket_path = ipc::start_listener(tx_ipc);

    let tray_opt: Rc<RefCell<Option<PanelTray>>> = Rc::new(RefCell::new(if opts.enable_tray {
        PanelTray::new(tx_tray)
    } else {
        None
    }));

    let window = gtk::Window::new(gtk::WindowType::Toplevel);
    window.set_title("AI Memory Cleaner");
    window.set_icon_name(Some("ai-memory-cleaner"));
    window.set_default_size(if opts.start_mini { 355 } else { 890 }, if opts.start_mini { 455 } else { 620 });
    window.set_position(gtk::WindowPosition::Center);
    add_class(&window, "cmm-window");

    // === Header Bar ===
    let header_bar = gtk::HeaderBar::new();
    header_bar.set_show_close_button(true);
    header_bar.set_title(Some("AI Memory Cleaner"));
    header_bar.set_subtitle(Some("Detecting GPU..."));
    add_class(&header_bar, "cmm-header");

    let mini_toggle_btn = gtk::Button::with_label("Mini Monitor");
    mini_toggle_btn.set_tooltip_text(Some("Switch between CleanMyMac Full View and Compact Live HUD"));
    header_bar.pack_end(&mini_toggle_btn);

    let pause_btn = gtk::Button::from_icon_name(Some("media-playback-pause-symbolic"), gtk::IconSize::SmallToolbar);
    pause_btn.set_tooltip_text(Some("Pause or resume 1-second live telemetry"));
    header_bar.pack_end(&pause_btn);

    let refresh_btn = gtk::Button::from_icon_name(Some("view-refresh-symbolic"), gtk::IconSize::SmallToolbar);
    refresh_btn.set_tooltip_text(Some("Refresh telemetry, AI services & junk scan"));
    header_bar.pack_end(&refresh_btn);

    let hide_tray_btn = gtk::Button::from_icon_name(Some("go-down-symbolic"), gtk::IconSize::SmallToolbar);
    hide_tray_btn.set_tooltip_text(Some("Hide to Zorin panel monitor"));
    if opts.enable_tray {
        header_bar.pack_end(&hide_tray_btn);
    }

    window.set_titlebar(Some(&header_bar));

    // === Root Stack: Full CleanMyMac View vs Mini Monitor HUD ===
    let root_stack = gtk::Stack::new();
    root_stack.set_transition_type(gtk::StackTransitionType::Crossfade);
    root_stack.set_transition_duration(180);

    // === Full Two-Pane Layout ===
    let full_hbox = gtk::Box::new(gtk::Orientation::Horizontal, 0);

    // -- Left Sidebar --
    let sidebar = gtk::Box::new(gtk::Orientation::Vertical, 6);
    sidebar.set_size_request(214, -1);
    add_class(&sidebar, "cmm-sidebar");

    let sec_lbl = gtk::Label::new(Some("CLEAN & MONITOR"));
    sec_lbl.set_xalign(0.0);
    add_class(&sec_lbl, "cmm-sidebar-section");
    sidebar.pack_start(&sec_lbl, false, false, 0);

    let (btn_smart, _c1) = make_nav_button("Smart Clean", "weather-clear-symbolic", "badge-smart");
    let (btn_monitor, _c2) = make_nav_button("Live Monitor", "utilities-system-monitor-symbolic", "badge-monitor");
    let (btn_models, nav_models_count) = make_nav_button("AI Models", "system-run-symbolic", "badge-models");
    let (btn_junk, nav_junk_count) = make_nav_button("System Junk", "user-trash-symbolic", "badge-junk");
    let (btn_procs, nav_procs_count) = make_nav_button("Processes", "applications-system-symbolic", "badge-procs");
    add_class(&btn_smart, "nav-active");

    for b in [&btn_smart, &btn_monitor, &btn_models, &btn_junk, &btn_procs] {
        sidebar.pack_start(b, false, false, 0);
    }

    // Spacer
    let spacer = gtk::Box::new(gtk::Orientation::Vertical, 0);
    sidebar.pack_start(&spacer, true, true, 0);

    // Pinned Live Health Footer Card in Sidebar
    let side_meter = gtk::Box::new(gtk::Orientation::Vertical, 6);
    add_class(&side_meter, "cmm-sidebar-meter");

    let sv_row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    let sv_t = gtk::Label::new(Some("VRAM"));
    add_class(&sv_t, "cmm-card-sub");
    let side_vram_val = gtk::Label::new(Some("--"));
    add_class(&side_vram_val, "cmm-small-val");
    sv_row.pack_start(&sv_t, false, false, 0);
    sv_row.pack_end(&side_vram_val, false, false, 0);

    let side_vram_bar = gtk::ProgressBar::new();
    add_class(&side_vram_bar, "cmm-bar");
    add_class(&side_vram_bar, "bar-vram");

    let sr_row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    let sr_t = gtk::Label::new(Some("RAM"));
    add_class(&sr_t, "cmm-card-sub");
    let side_ram_val = gtk::Label::new(Some("--"));
    add_class(&side_ram_val, "cmm-small-val");
    sr_row.pack_start(&sr_t, false, false, 0);
    sr_row.pack_end(&side_ram_val, false, false, 0);

    let side_ram_bar = gtk::ProgressBar::new();
    add_class(&side_ram_bar, "cmm-bar");
    add_class(&side_ram_bar, "bar-ram");

    let side_meta_lbl = gtk::Label::new(Some("GPU -- · CPU --"));
    side_meta_lbl.set_xalign(0.0);
    add_class(&side_meta_lbl, "cmm-card-sub");

    side_meter.pack_start(&sv_row, false, false, 0);
    side_meter.pack_start(&side_vram_bar, false, false, 0);
    side_meter.pack_start(&sr_row, false, false, 2);
    side_meter.pack_start(&side_ram_bar, false, false, 0);
    side_meter.pack_start(&side_meta_lbl, false, false, 2);
    sidebar.pack_end(&side_meter, false, false, 0);

    full_hbox.pack_start(&sidebar, false, false, 0);

    // -- Right Content Column (Banner + Stack) --
    let right_col = gtk::Box::new(gtk::Orientation::Vertical, 10);
    right_col.set_margin_top(14);
    right_col.set_margin_bottom(14);
    right_col.set_margin_start(18);
    right_col.set_margin_end(18);
    right_col.set_hexpand(true);

    // Result notification banner (hidden until an action runs)
    let banner_box = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    add_class(&banner_box, "cmm-result-banner");
    banner_box.set_no_show_all(true);
    let banner_txt_col = gtk::Box::new(gtk::Orientation::Vertical, 2);
    let banner_title = gtk::Label::new(None);
    banner_title.set_xalign(0.0);
    add_class(&banner_title, "cmm-card-title");
    let banner_sub = gtk::Label::new(None);
    banner_sub.set_xalign(0.0);
    banner_sub.set_line_wrap(true);
    add_class(&banner_sub, "cmm-card-sub");
    banner_txt_col.pack_start(&banner_title, false, false, 0);
    banner_txt_col.pack_start(&banner_sub, false, false, 0);
    let banner_close = gtk::Button::from_icon_name(Some("window-close-symbolic"), gtk::IconSize::SmallToolbar);
    add_class(&banner_close, "cmm-action-sm");
    banner_close.set_valign(gtk::Align::Center);
    banner_box.pack_start(&banner_txt_col, true, true, 0);
    banner_box.pack_end(&banner_close, false, false, 0);
    right_col.pack_start(&banner_box, false, false, 0);

    let content_stack = gtk::Stack::new();
    content_stack.set_transition_type(gtk::StackTransitionType::Crossfade);
    content_stack.set_transition_duration(150);
    content_stack.set_hexpand(true);
    content_stack.set_vexpand(true);

    // ========================================================
    // PAGE 1: SMART CLEAN (CleanMyMac Smart Care Hero)
    // ========================================================
    let smart_page = gtk::Box::new(gtk::Orientation::Vertical, 12);

    let orb_row = gtk::Box::new(gtk::Orientation::Vertical, 6);
    orb_row.set_halign(gtk::Align::Center);
    let hero_orb = HeroMemoryOrb::new(196);
    orb_row.pack_start(&hero_orb.widget, false, false, 0);

    let legend_row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    legend_row.set_halign(gtk::Align::Center);
    let leg_vram = gtk::Label::new(Some("Outer: GPU VRAM"));
    add_class(&leg_vram, "cmm-pill");
    add_class(&leg_vram, "pill-purple");
    let leg_ram = gtk::Label::new(Some("Inner: System RAM"));
    add_class(&leg_ram, "cmm-pill");
    add_class(&leg_ram, "pill-cyan");
    legend_row.pack_start(&leg_vram, false, false, 0);
    legend_row.pack_start(&leg_ram, false, false, 0);
    orb_row.pack_start(&legend_row, false, false, 0);
    smart_page.pack_start(&orb_row, false, false, 0);

    // 2x2 Frosted Glass Smart Care Tiles
    let tiles_grid = gtk::Grid::new();
    tiles_grid.set_row_spacing(10);
    tiles_grid.set_column_spacing(10);
    tiles_grid.set_column_homogeneous(true);

    // Tile 1: VRAM (clickable shortcut -> Live Monitor)
    let tile_vram_btn = gtk::Button::new();
    tile_vram_btn.set_relief(gtk::ReliefStyle::None);
    add_class(&tile_vram_btn, "cmm-card-interactive");
    let tile_vram = gtk::Box::new(gtk::Orientation::Vertical, 5);
    let tv_h = gtk::Label::new(Some("GPU VRAM  →"));
    tv_h.set_xalign(0.0);
    add_class(&tv_h, "cmm-card-title");
    let tile_vram_val = gtk::Label::new(Some("-- / --"));
    tile_vram_val.set_xalign(0.0);
    add_class(&tile_vram_val, "cmm-card-value");
    let tile_vram_bar = gtk::ProgressBar::new();
    add_class(&tile_vram_bar, "cmm-bar");
    add_class(&tile_vram_bar, "bar-vram");
    let tile_vram_sub = gtk::Label::new(Some("Scanning GPU..."));
    tile_vram_sub.set_xalign(0.0);
    add_class(&tile_vram_sub, "cmm-card-sub");
    tile_vram.pack_start(&tv_h, false, false, 0);
    tile_vram.pack_start(&tile_vram_val, false, false, 0);
    tile_vram.pack_start(&tile_vram_bar, false, false, 2);
    tile_vram.pack_start(&tile_vram_sub, false, false, 0);
    tile_vram_btn.add(&tile_vram);

    // Tile 2: System RAM (clickable shortcut -> Live Monitor)
    let tile_ram_btn = gtk::Button::new();
    tile_ram_btn.set_relief(gtk::ReliefStyle::None);
    add_class(&tile_ram_btn, "cmm-card-interactive");
    let tile_ram = gtk::Box::new(gtk::Orientation::Vertical, 5);
    let tr_h = gtk::Label::new(Some("System RAM  →"));
    tr_h.set_xalign(0.0);
    add_class(&tr_h, "cmm-card-title");
    let tile_ram_val = gtk::Label::new(Some("-- / --"));
    tile_ram_val.set_xalign(0.0);
    add_class(&tile_ram_val, "cmm-card-value");
    let tile_ram_bar = gtk::ProgressBar::new();
    add_class(&tile_ram_bar, "cmm-bar");
    add_class(&tile_ram_bar, "bar-ram");
    let tile_ram_sub = gtk::Label::new(Some("Scanning RAM..."));
    tile_ram_sub.set_xalign(0.0);
    add_class(&tile_ram_sub, "cmm-card-sub");
    tile_ram.pack_start(&tr_h, false, false, 0);
    tile_ram.pack_start(&tile_ram_val, false, false, 0);
    tile_ram.pack_start(&tile_ram_bar, false, false, 2);
    tile_ram.pack_start(&tile_ram_sub, false, false, 0);
    tile_ram_btn.add(&tile_ram);

    // Tile 3: AI Models (clickable shortcut -> AI Models tab)
    let tile_ai_btn = gtk::Button::new();
    tile_ai_btn.set_relief(gtk::ReliefStyle::None);
    add_class(&tile_ai_btn, "cmm-card-interactive");
    let tile_ai = gtk::Box::new(gtk::Orientation::Vertical, 5);
    let ta_h = gtk::Label::new(Some("AI Models & Engines  →"));
    ta_h.set_xalign(0.0);
    add_class(&ta_h, "cmm-card-title");
    let tile_ai_val = gtk::Label::new(Some("Checking..."));
    tile_ai_val.set_xalign(0.0);
    add_class(&tile_ai_val, "cmm-card-value");
    let tile_ai_sub = gtk::Label::new(Some("ComfyUI, Ollama, Forge, LM Studio"));
    tile_ai_sub.set_xalign(0.0);
    tile_ai_sub.set_ellipsize(gtk::pango::EllipsizeMode::End);
    add_class(&tile_ai_sub, "cmm-card-sub");
    tile_ai.pack_start(&ta_h, false, false, 0);
    tile_ai.pack_start(&tile_ai_val, false, false, 0);
    tile_ai.pack_start(&tile_ai_sub, false, false, 0);
    tile_ai_btn.add(&tile_ai);

    // Tile 4: System Junk (clickable shortcut -> System Junk tab)
    let tile_junk_btn = gtk::Button::new();
    tile_junk_btn.set_relief(gtk::ReliefStyle::None);
    add_class(&tile_junk_btn, "cmm-card-interactive");
    let tile_junk = gtk::Box::new(gtk::Orientation::Vertical, 5);
    let tj_h = gtk::Label::new(Some("System Junk & Caches  →"));
    tj_h.set_xalign(0.0);
    add_class(&tj_h, "cmm-card-title");
    let tile_junk_val = gtk::Label::new(Some("Scanning..."));
    tile_junk_val.set_xalign(0.0);
    add_class(&tile_junk_val, "cmm-card-value");
    let tile_junk_sub = gtk::Label::new(Some("App caches, GPU shaders & temp files"));
    tile_junk_sub.set_xalign(0.0);
    tile_junk_sub.set_ellipsize(gtk::pango::EllipsizeMode::End);
    add_class(&tile_junk_sub, "cmm-card-sub");
    tile_junk.pack_start(&tj_h, false, false, 0);
    tile_junk.pack_start(&tile_junk_val, false, false, 0);
    tile_junk.pack_start(&tile_junk_sub, false, false, 0);
    tile_junk_btn.add(&tile_junk);

    tiles_grid.attach(&tile_vram_btn, 0, 0, 1, 1);
    tiles_grid.attach(&tile_ram_btn, 1, 0, 1, 1);
    tiles_grid.attach(&tile_ai_btn, 0, 1, 1, 1);
    tiles_grid.attach(&tile_junk_btn, 1, 1, 1, 1);
    smart_page.pack_start(&tiles_grid, false, false, 0);

    // Bottom CleanMyMac Floating Pill Action Bar
    let action_bar = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    action_bar.set_halign(gtk::Align::Center);
    action_bar.set_margin_top(6);

    let hero_dump_btn = gtk::Button::with_label("Dump AI Models");
    hero_dump_btn.set_tooltip_text(Some("Unload ComfyUI, Ollama, A1111 & LM Studio models without closing apps (no password)"));
    add_class(&hero_dump_btn, "cmm-pill-btn");

    let hero_smart_btn = gtk::Button::with_label("Smart Clean");
    hero_smart_btn.set_tooltip_text(Some("Dump all AI models from VRAM and flush Linux kernel RAM caches"));
    add_class(&hero_smart_btn, "cmm-hero-btn");

    let hero_ram_btn = gtk::Button::with_label("Clear RAM Cache");
    hero_ram_btn.set_tooltip_text(Some("Flush Linux page cache, dentries & inodes (prompts Zorin password)"));
    add_class(&hero_ram_btn, "cmm-pill-btn");

    let hero_junk_btn = gtk::Button::with_label("Clean Junk");
    hero_junk_btn.set_tooltip_text(Some("Remove safe caches & temp files (ComfyUI temp, shaders, browser & app caches)"));
    add_class(&hero_junk_btn, "cmm-pill-btn");

    action_bar.pack_start(&hero_dump_btn, false, false, 0);
    action_bar.pack_start(&hero_smart_btn, false, false, 0);
    action_bar.pack_start(&hero_ram_btn, false, false, 0);
    action_bar.pack_start(&hero_junk_btn, false, false, 0);
    smart_page.pack_end(&action_bar, false, false, 4);

    // ========================================================
    // PAGE 2: LIVE MONITOR (Real-Time 60s Sparklines)
    // ========================================================
    let monitor_scroll = gtk::ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    monitor_scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    let monitor_page = gtk::Box::new(gtk::Orientation::Vertical, 11);

    let mon_hdr = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let mon_title_col = gtk::Box::new(gtk::Orientation::Vertical, 2);
    let mt = gtk::Label::new(Some("Live Monitor"));
    mt.set_xalign(0.0);
    add_class(&mt, "cmm-page-title");
    let mon_live_dot = gtk::Label::new(Some("● LIVE · 1.0s sampling"));
    mon_live_dot.set_xalign(0.0);
    add_class(&mon_live_dot, "cmm-live-dot");
    mon_title_col.pack_start(&mt, false, false, 0);
    mon_title_col.pack_start(&mon_live_dot, false, false, 0);

    let mon_clear_graphs_btn = gtk::Button::with_label("Reset Graphs");
    add_class(&mon_clear_graphs_btn, "cmm-action-sm");
    let mon_quick_dump_btn = gtk::Button::with_label("Dump Models");
    add_class(&mon_quick_dump_btn, "cmm-action-accent");
    let mon_quick_ram_btn = gtk::Button::with_label("Clear RAM");
    add_class(&mon_quick_ram_btn, "cmm-action-sm");

    mon_hdr.pack_start(&mon_title_col, true, true, 0);
    mon_hdr.pack_end(&mon_quick_ram_btn, false, false, 0);
    mon_hdr.pack_end(&mon_quick_dump_btn, false, false, 0);
    mon_hdr.pack_end(&mon_clear_graphs_btn, false, false, 0);
    monitor_page.pack_start(&mon_hdr, false, false, 0);

    // Chart Card 1: VRAM & GTT
    let vram_chart_card = make_card(8);
    let vc_hdr = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let vc_title = gtk::Label::new(Some("GPU VRAM & Shared GTT (60s)"));
    add_class(&vc_title, "cmm-card-title");
    let mon_vram_val = gtk::Label::new(Some("-- / --"));
    add_class(&mon_vram_val, "cmm-small-val");
    let mon_vram_peak = gtk::Label::new(Some("Peak 0%"));
    add_class(&mon_vram_peak, "cmm-pill");
    add_class(&mon_vram_peak, "pill-purple");
    let mon_gpu_pill = gtk::Label::new(Some("GPU --%"));
    add_class(&mon_gpu_pill, "cmm-pill");
    add_class(&mon_gpu_pill, "pill-cyan");
    vc_hdr.pack_start(&vc_title, false, false, 0);
    vc_hdr.pack_end(&mon_gpu_pill, false, false, 0);
    vc_hdr.pack_end(&mon_vram_peak, false, false, 0);
    vc_hdr.pack_end(&mon_vram_val, false, false, 4);

    let mon_vram_chart = RealtimeSparklineChart::new(
        60,
        104,
        (1.00, 0.31, 0.55),       // Pink-magenta VRAM
        Some((0.64, 0.48, 0.99)), // Dashed violet GTT
        true,
    );

    let gtt_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let mon_gtt_lbl = gtk::Label::new(Some("Shared GTT: --"));
    mon_gtt_lbl.set_xalign(0.0);
    add_class(&mon_gtt_lbl, "cmm-card-sub");
    let mon_gtt_bar = gtk::ProgressBar::new();
    mon_gtt_bar.set_hexpand(true);
    mon_gtt_bar.set_valign(gtk::Align::Center);
    add_class(&mon_gtt_bar, "cmm-bar");
    add_class(&mon_gtt_bar, "bar-gtt");
    gtt_row.pack_start(&mon_gtt_lbl, false, false, 0);
    gtt_row.pack_end(&mon_gtt_bar, true, true, 0);

    vram_chart_card.pack_start(&vc_hdr, false, false, 0);
    vram_chart_card.pack_start(&mon_vram_chart.widget, false, false, 0);
    vram_chart_card.pack_start(&gtt_row, false, false, 0);
    monitor_page.pack_start(&vram_chart_card, false, false, 0);

    // Chart Card 2: System RAM & Cache
    let ram_chart_card = make_card(8);
    let rc_hdr = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let rc_title = gtk::Label::new(Some("System RAM & Kernel Cache (60s)"));
    add_class(&rc_title, "cmm-card-title");
    let mon_ram_val = gtk::Label::new(Some("-- / --"));
    add_class(&mon_ram_val, "cmm-small-val");
    let mon_cache_pill = gtk::Label::new(Some("Cache --"));
    add_class(&mon_cache_pill, "cmm-pill");
    add_class(&mon_cache_pill, "pill-cyan");
    let mon_swap_pill = gtk::Label::new(Some("Swap 0 B"));
    add_class(&mon_swap_pill, "cmm-pill");
    add_class(&mon_swap_pill, "pill-muted");
    let mon_clear_swap_btn = gtk::Button::with_label("Clear Swap");
    add_class(&mon_clear_swap_btn, "cmm-action-sm");
    mon_clear_swap_btn.set_no_show_all(true);
    mon_clear_swap_btn.hide();

    rc_hdr.pack_start(&rc_title, false, false, 0);
    rc_hdr.pack_end(&mon_clear_swap_btn, false, false, 0);
    rc_hdr.pack_end(&mon_swap_pill, false, false, 0);
    rc_hdr.pack_end(&mon_cache_pill, false, false, 0);
    rc_hdr.pack_end(&mon_ram_val, false, false, 4);

    let mon_ram_chart = RealtimeSparklineChart::new(
        60,
        104,
        (0.18, 0.83, 0.75),       // Mint-cyan Active RAM
        Some((0.50, 0.56, 0.98)), // Dashed indigo Used+Cache
        true,
    );

    let ram_leg = gtk::Label::new(Some("Solid curve: Active app RAM  ·  Dashed curve: Active + Linux file/model cache"));
    ram_leg.set_xalign(0.0);
    add_class(&ram_leg, "cmm-card-sub");

    ram_chart_card.pack_start(&rc_hdr, false, false, 0);
    ram_chart_card.pack_start(&mon_ram_chart.widget, false, false, 0);
    ram_chart_card.pack_start(&ram_leg, false, false, 0);
    monitor_page.pack_start(&ram_chart_card, false, false, 0);

    // 4 Real-Time Mini Metric Tiles
    let stat_grid = gtk::Grid::new();
    stat_grid.set_column_spacing(9);
    stat_grid.set_column_homogeneous(true);

    let make_stat_tile = |title: &str| -> (gtk::Box, gtk::Label) {
        let b = gtk::Box::new(gtk::Orientation::Vertical, 3);
        add_class(&b, "cmm-mini-card");
        let t = gtk::Label::new(Some(title));
        t.set_xalign(0.0);
        add_class(&t, "cmm-card-sub");
        let v = gtk::Label::new(Some("--"));
        v.set_xalign(0.0);
        add_class(&v, "cmm-card-title");
        b.pack_start(&t, false, false, 0);
        b.pack_start(&v, false, false, 0);
        (b, v)
    };
    let (st1, stat_vram_free) = make_stat_tile("VRAM Free");
    let (st2, stat_ram_cache) = make_stat_tile("RAM Cache");
    let (st3, stat_gpu_load) = make_stat_tile("GPU Load & Temp");
    let (st4, stat_cpu_load) = make_stat_tile("CPU Load");
    stat_grid.attach(&st1, 0, 0, 1, 1);
    stat_grid.attach(&st2, 1, 0, 1, 1);
    stat_grid.attach(&st3, 2, 0, 1, 1);
    stat_grid.attach(&st4, 3, 0, 1, 1);
    monitor_page.pack_start(&stat_grid, false, false, 0);

    monitor_scroll.add(&monitor_page);

    // ========================================================
    // PAGE 3: AI MODELS
    // ========================================================
    let models_scroll = gtk::ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    models_scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    let models_page = gtk::Box::new(gtk::Orientation::Vertical, 11);

    let mh = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let mh_col = gtk::Box::new(gtk::Orientation::Vertical, 2);
    let mh_t = gtk::Label::new(Some("AI Models & Services"));
    mh_t.set_xalign(0.0);
    add_class(&mh_t, "cmm-page-title");
    let mh_s = gtk::Label::new(Some("Unload models cleanly from VRAM without losing your open workflow"));
    mh_s.set_xalign(0.0);
    add_class(&mh_s, "cmm-page-subtitle");
    mh_col.pack_start(&mh_t, false, false, 0);
    mh_col.pack_start(&mh_s, false, false, 0);

    let models_dump_all_btn = gtk::Button::with_label("Dump All Models");
    add_class(&models_dump_all_btn, "cmm-action-accent");
    models_dump_all_btn.set_valign(gtk::Align::Center);
    mh.pack_start(&mh_col, true, true, 0);
    mh.pack_end(&models_dump_all_btn, false, false, 0);
    models_page.pack_start(&mh, false, false, 0);

    let models_list_box = gtk::Box::new(gtk::Orientation::Vertical, 9);
    models_page.pack_start(&models_list_box, false, false, 0);

    let tip_card = make_card(4);
    let tip_t = gtk::Label::new(Some("How model unloading works"));
    tip_t.set_xalign(0.0);
    add_class(&tip_t, "cmm-card-title");
    let tip_b = gtk::Label::new(Some(
        "• ComfyUI: Calls POST /free (unload_models + free_memory) so your canvas stays open. Use Restart/Stop if PyTorch holds fragmented RAM.\n• Ollama: Calls ollama stop / keep_alive=0 to evict loaded LLMs from VRAM immediately.\n• A1111 / Forge & LM Studio: Automatically appear whenever running on :7860 or :1234."
    ));
    tip_b.set_xalign(0.0);
    tip_b.set_line_wrap(true);
    add_class(&tip_b, "cmm-card-sub");
    tip_card.pack_start(&tip_t, false, false, 0);
    tip_card.pack_start(&tip_b, false, false, 0);
    models_page.pack_start(&tip_card, false, false, 4);

    models_scroll.add(&models_page);

    // ========================================================
    // PAGE 4: SYSTEM JUNK (Cache & Temp Cleaner)
    // ========================================================
    let junk_page = gtk::Box::new(gtk::Orientation::Vertical, 10);

    let jh = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let jh_col = gtk::Box::new(gtk::Orientation::Vertical, 2);
    let jh_t = gtk::Label::new(Some("System Junk & Caches"));
    jh_t.set_xalign(0.0);
    add_class(&jh_t, "cmm-page-title");
    let junk_sub_lbl = gtk::Label::new(Some("Safe, regenerable caches & temp files — never touches personal files or ComfyUI outputs"));
    junk_sub_lbl.set_xalign(0.0);
    add_class(&junk_sub_lbl, "cmm-page-subtitle");
    jh_col.pack_start(&jh_t, false, false, 0);
    jh_col.pack_start(&junk_sub_lbl, false, false, 0);

    let junk_rescan_btn = gtk::Button::with_label("Rescan");
    add_class(&junk_rescan_btn, "cmm-action-sm");
    junk_rescan_btn.set_valign(gtk::Align::Center);

    let junk_clean_btn = gtk::Button::with_label("Clean Selected");
    add_class(&junk_clean_btn, "cmm-action-green");
    junk_clean_btn.set_valign(gtk::Align::Center);

    jh.pack_start(&jh_col, true, true, 0);
    jh.pack_end(&junk_clean_btn, false, false, 0);
    jh.pack_end(&junk_rescan_btn, false, false, 0);
    junk_page.pack_start(&jh, false, false, 0);

    let junk_summary = make_card(2);
    let junk_total_lbl = gtk::Label::new(Some("Scanning cache & temp folders..."));
    junk_total_lbl.set_xalign(0.0);
    add_class(&junk_total_lbl, "cmm-card-title");
    junk_summary.pack_start(&junk_total_lbl, false, false, 0);
    junk_page.pack_start(&junk_summary, false, false, 0);

    let junk_scroll = gtk::ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    junk_scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    let junk_list_box = gtk::Box::new(gtk::Orientation::Vertical, 7);
    junk_scroll.add(&junk_list_box);
    junk_page.pack_start(&junk_scroll, true, true, 0);

    // ========================================================
    // PAGE 5: GPU & AI PROCESSES
    // ========================================================
    let procs_page = gtk::Box::new(gtk::Orientation::Vertical, 10);

    let ph = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let ph_col = gtk::Box::new(gtk::Orientation::Vertical, 2);
    let ph_t = gtk::Label::new(Some("GPU & AI Processes"));
    ph_t.set_xalign(0.0);
    add_class(&ph_t, "cmm-page-title");
    let procs_count_lbl = gtk::Label::new(Some("Live VRAM, Shared GTT, and RAM usage"));
    procs_count_lbl.set_xalign(0.0);
    add_class(&procs_count_lbl, "cmm-page-subtitle");
    ph_col.pack_start(&ph_t, false, false, 0);
    ph_col.pack_start(&procs_count_lbl, false, false, 0);

    let show_all_lbl = gtk::Label::new(Some("Show desktop GPU apps"));
    add_class(&show_all_lbl, "cmm-card-sub");
    let show_all_switch = gtk::Switch::new();
    show_all_switch.set_valign(gtk::Align::Center);

    ph.pack_start(&ph_col, true, true, 0);
    ph.pack_end(&show_all_switch, false, false, 0);
    ph.pack_end(&show_all_lbl, false, false, 4);
    procs_page.pack_start(&ph, false, false, 0);

    let procs_scroll = gtk::ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    procs_scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    let procs_list_box = gtk::Box::new(gtk::Orientation::Vertical, 7);
    procs_scroll.add(&procs_list_box);
    procs_page.pack_start(&procs_scroll, true, true, 0);

    content_stack.add_named(&smart_page, "smart");
    content_stack.add_named(&monitor_scroll, "monitor");
    content_stack.add_named(&models_scroll, "models");
    content_stack.add_named(&junk_page, "junk");
    content_stack.add_named(&procs_page, "procs");
    right_col.pack_start(&content_stack, true, true, 0);

    full_hbox.pack_start(&right_col, true, true, 0);

    // ========================================================
    // COMPACT MINI MONITOR HUD (CleanMyMac Menu Inspired!)
    // ========================================================
    let mini_box = gtk::Box::new(gtk::Orientation::Vertical, 10);
    mini_box.set_margin_top(12);
    mini_box.set_margin_bottom(14);
    mini_box.set_margin_start(14);
    mini_box.set_margin_end(14);

    let mini_status_lbl = gtk::Label::new(Some("● LIVE · Scanning GPU..."));
    mini_status_lbl.set_xalign(0.0);
    add_class(&mini_status_lbl, "cmm-live-dot");
    mini_box.pack_start(&mini_status_lbl, false, false, 0);

    let rings_card = make_card(8);
    let rings_row = gtk::Box::new(gtk::Orientation::Horizontal, 16);
    rings_row.set_halign(gtk::Align::Center);
    let mini_vram_ring = MiniRingGauge::new("VRAM", "vram", 112);
    let mini_ram_ring = MiniRingGauge::new("RAM", "ram", 112);
    rings_row.pack_start(&mini_vram_ring.widget, false, false, 0);
    rings_row.pack_start(&mini_ram_ring.widget, false, false, 0);
    rings_card.pack_start(&rings_row, false, false, 0);

    let mini_spark = RealtimeSparklineChart::new(
        45,
        66,
        (1.00, 0.31, 0.55),
        Some((0.18, 0.83, 0.75)),
        false,
    );
    rings_card.pack_start(&mini_spark.widget, false, false, 0);

    let mini_sub_lbl = gtk::Label::new(Some("Cache -- · GTT --"));
    mini_sub_lbl.set_xalign(0.5);
    add_class(&mini_sub_lbl, "cmm-card-sub");
    rings_card.pack_start(&mini_sub_lbl, false, false, 0);
    mini_box.pack_start(&rings_card, false, false, 0);

    let mini_smart_btn = gtk::Button::with_label("Smart Clean");
    add_class(&mini_smart_btn, "cmm-hero-btn");
    mini_box.pack_start(&mini_smart_btn, false, false, 2);

    let mini_btn_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    mini_btn_row.set_homogeneous(true);
    let mini_dump_btn = gtk::Button::with_label("Dump Models");
    add_class(&mini_dump_btn, "cmm-pill-btn");
    let mini_ram_btn = gtk::Button::with_label("Clear RAM");
    add_class(&mini_ram_btn, "cmm-pill-btn");
    mini_btn_row.pack_start(&mini_dump_btn, true, true, 0);
    mini_btn_row.pack_start(&mini_ram_btn, true, true, 0);
    mini_box.pack_start(&mini_btn_row, false, false, 0);

    root_stack.add_named(&full_hbox, "full");
    root_stack.add_named(&mini_box, "mini");
    if opts.start_mini {
        root_stack.set_visible_child_name("mini");
        mini_toggle_btn.set_label("Full View");
        add_class(&mini_toggle_btn, "active-pill");
    }

    window.add(&root_stack);

    let live_enabled = Arc::new(AtomicBool::new(true));
    let force_detail_refresh = Arc::new(AtomicBool::new(true));

    let ui = Rc::new(AppUi {
        window: window.clone(),
        header_bar,
        root_stack,
        content_stack,
        mini_toggle_btn,
        pause_btn,
        mini_mode: RefCell::new(opts.start_mini),
        live_enabled: live_enabled.clone(),
        force_detail_refresh: force_detail_refresh.clone(),
        busy: RefCell::new(false),
        show_desktop_procs: RefCell::new(false),
        notified_tray_hide: RefCell::new(false),
        nav_buttons: vec![
            ("smart".into(), btn_smart),
            ("monitor".into(), btn_monitor),
            ("models".into(), btn_models),
            ("junk".into(), btn_junk),
            ("procs".into(), btn_procs),
        ],
        nav_models_count,
        nav_junk_count,
        nav_procs_count,
        side_vram_val,
        side_vram_bar,
        side_ram_val,
        side_ram_bar,
        side_meta_lbl,
        banner_box,
        banner_title,
        banner_sub,
        hero_orb,
        tile_vram_val,
        tile_vram_sub,
        tile_vram_bar,
        tile_ram_val,
        tile_ram_sub,
        tile_ram_bar,
        tile_ai_val,
        tile_ai_sub,
        tile_junk_val,
        tile_junk_sub,
        hero_smart_btn,
        hero_dump_btn,
        hero_ram_btn,
        hero_junk_btn,
        mon_live_dot,
        mon_vram_val,
        mon_vram_peak,
        mon_gpu_pill,
        mon_vram_chart,
        mon_gtt_lbl,
        mon_gtt_bar,
        mon_ram_val,
        mon_cache_pill,
        mon_swap_pill,
        mon_clear_swap_btn,
        mon_ram_chart,
        stat_vram_free,
        stat_ram_cache,
        stat_gpu_load,
        stat_cpu_load,
        models_list_box,
        models_dump_all_btn,
        junk_total_lbl,
        junk_list_box,
        junk_clean_btn,
        junk_rescan_btn,
        junk_report: RefCell::new(JunkScanReport::default()),
        junk_selected: RefCell::new(vec![
            JunkKind::ComfyTempCache,
            JunkKind::AiGpuShaders,
            JunkKind::BrowserCaches,
            JunkKind::DesktopAppCaches,
            JunkKind::UserTempFiles,
        ]),
        procs_scroll,
        procs_list_box,
        procs_count_lbl,
        mini_status_lbl,
        mini_vram_ring,
        mini_ram_ring,
        mini_spark,
        mini_sub_lbl,
        mini_smart_btn,
        mini_dump_btn,
        mini_ram_btn,
        last_services: RefCell::new(Vec::new()),
        last_services_fp: RefCell::new(String::new()),
        last_processes: RefCell::new(Vec::new()),
        last_procs_fp: RefCell::new(String::new()),
        tx_events: tx_events.clone(),
    });

    // === Connect Navigation Buttons ===
    for (page_id, btn) in &ui.nav_buttons {
        let u = ui.clone();
        let pid = page_id.clone();
        btn.connect_clicked(move |_| {
            navigate_to(&u, &pid);
        });
    }
    {
        let u = ui.clone();
        tile_vram_btn.connect_clicked(move |_| navigate_to(&u, "monitor"));
    }
    {
        let u = ui.clone();
        tile_ram_btn.connect_clicked(move |_| navigate_to(&u, "monitor"));
    }
    {
        let u = ui.clone();
        tile_ai_btn.connect_clicked(move |_| navigate_to(&u, "models"));
    }
    {
        let u = ui.clone();
        tile_junk_btn.connect_clicked(move |_| navigate_to(&u, "junk"));
    }

    // Banner dismiss
    {
        let b = ui.banner_box.clone();
        banner_close.connect_clicked(move |_| {
            b.hide();
        });
    }

    // Mini Monitor toggle
    {
        let u = ui.clone();
        ui.mini_toggle_btn.connect_clicked(move |_| {
            let next = !*u.mini_mode.borrow();
            set_mini_mode(&u, next);
        });
    }

    // Pause/Play Live Monitor
    {
        let u = ui.clone();
        ui.pause_btn.connect_clicked(move |btn| {
            let next = !u.live_enabled.load(Ordering::Relaxed);
            u.live_enabled.store(next, Ordering::Relaxed);
            if next {
                btn.set_image(Some(&gtk::Image::from_icon_name(
                    Some("media-playback-pause-symbolic"),
                    gtk::IconSize::SmallToolbar,
                )));
                u.mon_live_dot.set_text("● LIVE · 1.0s sampling");
                remove_class(&u.mon_live_dot, "cmm-paused-dot");
                add_class(&u.mon_live_dot, "cmm-live-dot");
            } else {
                btn.set_image(Some(&gtk::Image::from_icon_name(
                    Some("media-playback-start-symbolic"),
                    gtk::IconSize::SmallToolbar,
                )));
                u.mon_live_dot.set_text("❚❚ PAUSED");
                remove_class(&u.mon_live_dot, "cmm-live-dot");
                add_class(&u.mon_live_dot, "cmm-paused-dot");
            }
        });
    }

    // Manual Refresh button
    {
        let u = ui.clone();
        refresh_btn.connect_clicked(move |_| {
            u.force_detail_refresh.store(true, Ordering::Relaxed);
            trigger_junk_scan(&u);
        });
    }

    // Hide to Panel button
    {
        let u = ui.clone();
        hide_tray_btn.connect_clicked(move |_| {
            u.window.hide();
        });
    }

    // Reset live graphs
    {
        let u = ui.clone();
        mon_clear_graphs_btn.connect_clicked(move |_| {
            u.mon_vram_chart.clear();
            u.mon_ram_chart.clear();
            u.mini_spark.clear();
            u.mon_vram_peak.set_text("Peak 0%");
        });
    }

    // Show desktop GPU processes toggle
    {
        let u = ui.clone();
        show_all_switch.connect_state_set(move |_sw, state| {
            *u.show_desktop_procs.borrow_mut() = state;
            u.last_procs_fp.borrow_mut().clear();
            rebuild_processes_ui(&u);
            glib::Propagation::Proceed
        });
    }

    // Connect Hero & Quick Actions
    connect_action_btn(&ui, &ui.hero_smart_btn, "Running Smart Clean...", || cleaner::full_cleanup(false));
    connect_action_btn(&ui, &ui.mini_smart_btn, "Running Smart Clean...", || cleaner::full_cleanup(false));
    connect_action_btn(&ui, &ui.hero_dump_btn, "Dumping AI models...", || cleaner::dump_all_ai_models(None));
    connect_action_btn(&ui, &ui.mini_dump_btn, "Dumping AI models...", || cleaner::dump_all_ai_models(None));
    connect_action_btn(&ui, &mon_quick_dump_btn, "Dumping AI models...", || cleaner::dump_all_ai_models(None));
    connect_action_btn(&ui, &ui.models_dump_all_btn, "Dumping AI models...", || cleaner::dump_all_ai_models(None));
    connect_action_btn(&ui, &ui.hero_ram_btn, "Clearing RAM cache...", || cleaner::clear_ram_cache(false));
    connect_action_btn(&ui, &ui.mini_ram_btn, "Clearing RAM cache...", || cleaner::clear_ram_cache(false));
    connect_action_btn(&ui, &mon_quick_ram_btn, "Clearing RAM cache...", || cleaner::clear_ram_cache(false));
    connect_action_btn(&ui, &ui.mon_clear_swap_btn, "Clearing RAM cache & Swap...", || cleaner::clear_ram_cache(true));

    // Hero Clean Junk button & System Junk Clean Selected button
    {
        let u = ui.clone();
        ui.hero_junk_btn.connect_clicked(move |_| {
            run_clean_junk_action(&u);
        });
    }
    {
        let u = ui.clone();
        ui.junk_clean_btn.connect_clicked(move |_| {
            run_clean_junk_action(&u);
        });
    }
    {
        let u = ui.clone();
        ui.junk_rescan_btn.connect_clicked(move |_| {
            trigger_junk_scan(&u);
        });
    }

    // Window close: hide to Zorin panel if tray is active, else quit cleanly
    {
        let u = ui.clone();
        let has_tray = tray_opt.borrow().is_some();
        window.connect_delete_event(move |win, _| {
            if has_tray {
                win.hide();
                if !*u.notified_tray_hide.borrow() {
                    *u.notified_tray_hide.borrow_mut() = true;
                    cleaner::send_desktop_notification(
                        "AI Memory Cleaner",
                        "Still monitoring live VRAM & RAM in your Zorin panel. Click the panel indicator to reopen or Quit.",
                    );
                }
                glib::Propagation::Stop
            } else {
                gtk::main_quit();
                glib::Propagation::Proceed
            }
        });
    }

    // Ctrl+Q keyboard shortcut to quit cleanly anytime
    {
        window.connect_key_press_event(|_, ev| {
            let ctrl = ev.state().contains(gdk::ModifierType::CONTROL_MASK);
            if ctrl && matches!(ev.keyval().name().as_deref(), Some("q") | Some("Q")) {
                gtk::main_quit();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
    }

    // === Spawn Dedicated 1Hz Background Telemetry Thread ===
    {
        let tx = tx_events.clone();
        let live_flag = live_enabled.clone();
        let force_flag = force_detail_refresh.clone();
        thread::spawn(move || {
            let mut monitor = SystemMonitor::new();
            let mut tick: u64 = 0;
            loop {
                let forced = force_flag.swap(false, Ordering::Relaxed);
                if forced || live_flag.load(Ordering::Relaxed) {
                    let include_details = forced || tick % 3 == 0;
                    let snap = monitor.get_snapshot(include_details);
                    if tx.send(WorkerEvent::Snapshot(snap)).is_err() {
                        break;
                    }
                    tick = tick.wrapping_add(1);
                }
                thread::sleep(Duration::from_millis(1000));
            }
        });
    }

    // Kick off initial background Junk Scan so startup is instant (<60ms)
    trigger_junk_scan(&ui);

    // === Drain Worker & Tray Channels on GTK Main Loop ===
    {
        let u = ui.clone();
        let tray_ref = tray_opt.clone();
        glib::timeout_add_local(Duration::from_millis(150), move || {
            while let Ok(ev) = rx_events.try_recv() {
                match ev {
                    WorkerEvent::Snapshot(snap) => {
                        apply_snapshot(&u, &snap);
                        if let Some(ref mut tr) = *tray_ref.borrow_mut() {
                            tr.update(&snap);
                        }
                    }
                    WorkerEvent::JunkScanned(report) => {
                        apply_junk_report(&u, report);
                    }
                    WorkerEvent::ActionFinished(res) => {
                        finish_action(&u, res);
                    }
                }
            }

            while let Ok(cmd) = rx_ipc.try_recv() {
                match cmd {
                    IpcCommand::ShowFull => {
                        set_mini_mode(&u, false);
                        u.window.show_all();
                        u.window.present();
                    }
                    IpcCommand::ShowMini => {
                        set_mini_mode(&u, true);
                        u.window.show_all();
                        u.window.present();
                    }
                    IpcCommand::ToggleTrayNoop => {}
                }
            }

            while let Ok(cmd) = rx_tray.try_recv() {
                match cmd {
                    TrayCommand::ShowFull => {
                        set_mini_mode(&u, false);
                        u.window.show_all();
                        u.window.present();
                    }
                    TrayCommand::ShowMini => {
                        set_mini_mode(&u, true);
                        u.window.show_all();
                        u.window.present();
                    }
                    TrayCommand::SmartClean => {
                        run_bg_action(&u, "Running Smart Clean...", || cleaner::full_cleanup(false));
                    }
                    TrayCommand::DumpModels => {
                        run_bg_action(&u, "Dumping AI models...", || cleaner::dump_all_ai_models(None));
                    }
                    TrayCommand::ClearRamCache => {
                        run_bg_action(&u, "Clearing RAM cache...", || cleaner::clear_ram_cache(false));
                    }
                    TrayCommand::CleanDefaultJunk => {
                        run_clean_junk_action(&u);
                    }
                    TrayCommand::Quit => {
                        gtk::main_quit();
                        return glib::ControlFlow::Break;
                    }
                }
            }

            glib::ControlFlow::Continue
        });
    }

    if !opts.start_in_tray {
        window.show_all();
    }
    gtk::main();
    ipc::cleanup_socket(ipc_socket_path.as_ref());
}

fn navigate_to(ui: &Rc<AppUi>, page_id: &str) {
    ui.content_stack.set_visible_child_name(page_id);
    for (k, b) in &ui.nav_buttons {
        if k == page_id {
            add_class(b, "nav-active");
        } else {
            remove_class(b, "nav-active");
        }
    }
}

fn set_mini_mode(ui: &Rc<AppUi>, mini: bool) {
    *ui.mini_mode.borrow_mut() = mini;
    if mini {
        ui.root_stack.set_visible_child_name("mini");
        ui.mini_toggle_btn.set_label("Full View");
        add_class(&ui.mini_toggle_btn, "active-pill");
        ui.window.set_resizable(true);
        ui.window.resize(355, 455);
    } else {
        ui.root_stack.set_visible_child_name("full");
        ui.mini_toggle_btn.set_label("Mini Monitor");
        remove_class(&ui.mini_toggle_btn, "active-pill");
        ui.window.set_resizable(true);
        ui.window.resize(890, 620);
    }
}

fn set_buttons_busy(ui: &Rc<AppUi>, busy: bool, label: Option<&str>) {
    *ui.busy.borrow_mut() = busy;
    ui.hero_orb.set_busy(busy, label);
    for btn in [
        &ui.hero_smart_btn,
        &ui.hero_dump_btn,
        &ui.hero_ram_btn,
        &ui.hero_junk_btn,
        &ui.models_dump_all_btn,
        &ui.junk_clean_btn,
        &ui.mini_smart_btn,
        &ui.mini_dump_btn,
        &ui.mini_ram_btn,
    ] {
        btn.set_sensitive(!busy);
    }
}

fn run_bg_action<F>(ui: &Rc<AppUi>, status_text: &str, work: F)
where
    F: FnOnce() -> ActionResult + Send + 'static,
{
    if *ui.busy.borrow() {
        return;
    }
    set_buttons_busy(ui, true, Some(status_text));
    let tx = ui.tx_events.clone();
    thread::spawn(move || {
        let res = work();
        let _ = tx.send(WorkerEvent::ActionFinished(res));
    });
}

fn connect_action_btn<F>(ui: &Rc<AppUi>, btn: &gtk::Button, status: &'static str, work: F)
where
    F: Fn() -> ActionResult + Send + Sync + 'static,
{
    let u = ui.clone();
    let f = Arc::new(work);
    btn.connect_clicked(move |_| {
        let f_cl = f.clone();
        run_bg_action(&u, status, move || f_cl());
    });
}

fn trigger_junk_scan(ui: &Rc<AppUi>) {
    ui.junk_total_lbl.set_text("Scanning cache & temp folders...");
    ui.junk_rescan_btn.set_sensitive(false);
    let tx = ui.tx_events.clone();
    thread::spawn(move || {
        let report = junk::scan_junk();
        let _ = tx.send(WorkerEvent::JunkScanned(report));
    });
}

fn run_clean_junk_action(ui: &Rc<AppUi>) {
    let cats = ui.junk_report.borrow().categories.clone();
    let selected = ui.junk_selected.borrow().clone();
    if cats.is_empty() {
        trigger_junk_scan(ui);
        return;
    }
    if selected.is_empty() {
        show_banner(ui, "Nothing selected", "Tick at least one cache or temp category to clean.", true);
        return;
    }
    run_bg_action(ui, "Cleaning caches & temp...", move || {
        junk::clean_selected_junk(&cats, &selected)
    });
}

fn show_banner(ui: &Rc<AppUi>, title: &str, subtitle: &str, is_warn: bool) {
    ui.banner_title.set_text(title);
    ui.banner_sub.set_text(subtitle);
    if is_warn {
        add_class(&ui.banner_box, "banner-warn");
    } else {
        remove_class(&ui.banner_box, "banner-warn");
    }
    ui.banner_box.show_all();
}

fn finish_action(ui: &Rc<AppUi>, res: ActionResult) {
    set_buttons_busy(ui, false, None);
    let delta = res.format_delta();
    let title = if delta.is_empty() {
        res.title.clone()
    } else {
        format!("{} — {}", res.title, delta)
    };
    let sub = if res.details.is_empty() {
        "Memory telemetry updated.".to_string()
    } else {
        res.details.iter().take(3).cloned().collect::<Vec<_>>().join(" · ")
    };

    show_banner(ui, &title, &sub, !res.ok || res.cancelled);

    // If the window is hidden (triggered from Zorin Panel Tray), show a crisp desktop notification!
    if !ui.window.is_visible() {
        cleaner::send_desktop_notification(&title, &sub);
    }

    // Force immediate refresh of VRAM/RAM/AI services and rescan junk if disk files were cleaned
    ui.force_detail_refresh.store(true, Ordering::Relaxed);
    if res.disk_freed > 0 {
        trigger_junk_scan(ui);
    }
}

fn apply_snapshot(ui: &Rc<AppUi>, snap: &SystemSnapshot) {
    let ram = &snap.ram;
    let gpu = &snap.gpu;

    // Header subtitle
    if gpu.available {
        let mut sub = gpu.name.clone();
        if let Some(t) = gpu.temp_c {
            sub.push_str(&format!(" · {t}°C"));
        }
        ui.header_bar.set_subtitle(Some(&sub));
    } else {
        ui.header_bar.set_subtitle(Some("Zorin OS · Linux Memory Monitor"));
    }

    // Sidebar live meters
    if gpu.available {
        ui.side_vram_val.set_text(&format!(
            "{} / {}",
            format_bytes_short(gpu.vram_used),
            format_bytes_short(gpu.vram_total)
        ));
        set_bar_pressure(&ui.side_vram_bar, gpu.vram_percent(), "bar-vram");
    } else {
        ui.side_vram_val.set_text("N/A");
        ui.side_vram_bar.set_fraction(0.0);
    }
    ui.side_ram_val.set_text(&format!(
        "{} / {}",
        format_bytes_short(ram.used),
        format_bytes_short(ram.total)
    ));
    set_bar_pressure(&ui.side_ram_bar, ram.used_percent(), "bar-ram");

    let mut meta = String::new();
    if let Some(load) = gpu.busy_percent {
        meta.push_str(&format!("GPU {load}%"));
    }
    if let Some(temp) = gpu.temp_c {
        if !meta.is_empty() {
            meta.push_str(" · ");
        }
        meta.push_str(&format!("{temp}°C"));
    }
    if !meta.is_empty() {
        meta.push_str(" · ");
    }
    meta.push_str(&format!("CPU {:.0}%", snap.cpu_percent));
    ui.side_meta_lbl.set_text(&meta);

    // Hero Orb + Smart Clean tiles
    let peak_mem = if gpu.available {
        gpu.vram_percent().max(ram.used_percent())
    } else {
        ram.used_percent()
    };
    let health_label = if peak_mem >= 85.0 {
        "Memory Full"
    } else if peak_mem >= 68.0 {
        "Heavy Load"
    } else {
        "Memory Healthy"
    };
    let orb_sub = if gpu.available {
        format!(
            "VRAM {} · RAM {}",
            format_bytes_short(gpu.vram_used),
            format_bytes_short(ram.used)
        )
    } else {
        format!("RAM {} / {}", format_bytes_short(ram.used), format_bytes_short(ram.total))
    };
    if !*ui.busy.borrow() {
        ui.hero_orb.set_metrics(
            gpu.vram_percent(),
            ram.used_percent(),
            health_label,
            &orb_sub,
            gpu.available,
        );
    }

    if gpu.available {
        ui.tile_vram_val.set_text(&format!(
            "{} / {}",
            format_bytes(gpu.vram_used),
            format_bytes(gpu.vram_total)
        ));
        set_bar_pressure(&ui.tile_vram_bar, gpu.vram_percent(), "bar-vram");
        let gtt_info = if gpu.gtt_total > 0 {
            format!(" · GTT {}", format_bytes(gpu.gtt_used))
        } else {
            String::new()
        };
        ui.tile_vram_sub
            .set_text(&format!("{} free{}", format_bytes(gpu.vram_free()), gtt_info));
    } else {
        ui.tile_vram_val.set_text("No GPU");
        ui.tile_vram_bar.set_fraction(0.0);
        ui.tile_vram_sub.set_text("Dedicated VRAM not detected");
    }

    ui.tile_ram_val.set_text(&format!(
        "{} / {}",
        format_bytes(ram.used),
        format_bytes(ram.total)
    ));
    set_bar_pressure(&ui.tile_ram_bar, ram.used_percent(), "bar-ram");
    ui.tile_ram_sub.set_text(&format!(
        "{} cache · {} available",
        format_bytes(ram.reclaimable_cache()),
        format_bytes(ram.available)
    ));

    // Live Monitor charts & tiles
    ui.mon_vram_chart.push(
        gpu.vram_percent(),
        if gpu.gtt_total > 0 {
            Some(gpu.gtt_percent())
        } else {
            None
        },
    );
    ui.mon_ram_chart
        .push(ram.used_percent(), Some(ram.total_occupied_percent()));

    if gpu.available {
        ui.mon_vram_val.set_text(&format!(
            "{} / {} ({:.0}%)",
            format_bytes(gpu.vram_used),
            format_bytes(gpu.vram_total),
            gpu.vram_percent()
        ));
        ui.mon_vram_peak
            .set_text(&format!("Peak {:.0}%", ui.mon_vram_chart.peak_primary()));
        let mut gp = format!("GPU {}%", gpu.busy_percent.unwrap_or(0));
        if let Some(t) = gpu.temp_c {
            gp.push_str(&format!(" · {t}°C"));
        }
        ui.mon_gpu_pill.set_text(&gp);
        if gpu.gtt_total > 0 {
            ui.mon_gtt_lbl.set_text(&format!(
                "Shared GTT: {} / {} ({:.0}%)",
                format_bytes(gpu.gtt_used),
                format_bytes(gpu.gtt_total),
                gpu.gtt_percent()
            ));
            set_bar_pressure(&ui.mon_gtt_bar, gpu.gtt_percent(), "bar-gtt");
        }
        ui.stat_vram_free.set_text(&format_bytes(gpu.vram_free()));
        ui.stat_gpu_load.set_text(&gp);
    } else {
        ui.stat_vram_free.set_text("N/A");
        ui.stat_gpu_load.set_text("N/A");
    }

    ui.mon_ram_val.set_text(&format!(
        "{} / {} ({:.0}%)",
        format_bytes(ram.used),
        format_bytes(ram.total),
        ram.used_percent()
    ));
    ui.mon_cache_pill
        .set_text(&format!("Cache {}", format_bytes(ram.reclaimable_cache())));
    if ram.swap_used > 1024 * 1024 {
        ui.mon_swap_pill
            .set_text(&format!("Swap {}", format_bytes(ram.swap_used)));
        set_pill_style(&ui.mon_swap_pill, "pill-amber");
        ui.mon_clear_swap_btn.show();
    } else {
        ui.mon_swap_pill.set_text("Swap 0 B");
        set_pill_style(&ui.mon_swap_pill, "pill-muted");
        ui.mon_clear_swap_btn.hide();
    }
    ui.stat_ram_cache
        .set_text(&format_bytes(ram.reclaimable_cache()));
    ui.stat_cpu_load
        .set_text(&format!("{:.0}%", snap.cpu_percent));

    // Mini Monitor HUD updates
    ui.mini_vram_ring
        .set_data(gpu.vram_percent(), &format_bytes(gpu.vram_used));
    ui.mini_ram_ring
        .set_data(ram.used_percent(), &format_bytes(ram.used));
    ui.mini_spark.push(gpu.vram_percent(), Some(ram.used_percent()));
    ui.mini_status_lbl
        .set_text(&format!("● LIVE · {} · {}", gpu.short_name, meta));
    ui.mini_sub_lbl.set_text(&format!(
        "Cache {} · GTT {} · Free VRAM {}",
        format_bytes(ram.reclaimable_cache()),
        format_bytes(gpu.gtt_used),
        format_bytes(gpu.vram_free())
    ));

    // Detailed services & processes (arrives every 3s or immediately after actions)
    if !snap.services.is_empty() {
        *ui.last_services.borrow_mut() = snap.services.clone();
        *ui.last_processes.borrow_mut() = snap.processes.clone();
        rebuild_services_ui(ui);
        rebuild_processes_ui(ui);
    }
}

fn services_fingerprint(services: &[AiServiceStatus]) -> String {
    let mut fp = String::new();
    for s in services {
        fp.push_str(&format!(
            "{}:{}:{}:{}:{}:{}:{}:{}|",
            s.service_id,
            s.running,
            s.busy,
            s.summary,
            s.vram_reported / (8 * 1024 * 1024),
            s.can_unload,
            s.can_restart,
            s.can_stop
        ));
    }
    fp
}

fn rebuild_services_ui(ui: &Rc<AppUi>) {
    let services = ui.last_services.borrow().clone();
    let fp = services_fingerprint(&services);
    if *ui.last_services_fp.borrow() == fp {
        return;
    }
    *ui.last_services_fp.borrow_mut() = fp;
    let running_count = services.iter().filter(|s| s.running).count();

    if running_count > 0 {
        ui.nav_models_count.set_text(&running_count.to_string());
        add_class(&ui.nav_models_count, "count-active");
        ui.nav_models_count.show();
        let active_names: Vec<&str> = services
            .iter()
            .filter(|s| s.running)
            .map(|s| s.name.as_str())
            .collect();
        ui.tile_ai_val.set_text(&format!("{running_count} Running"));
        ui.tile_ai_sub.set_text(&active_names.join(" · "));
    } else {
        ui.nav_models_count.hide();
        ui.tile_ai_val.set_text("All Offline");
        ui.tile_ai_sub.set_text("ComfyUI & Ollama not running");
    }

    for child in ui.models_list_box.children() {
        ui.models_list_box.remove(&child);
    }

    for svc in services {
        let card = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        add_class(&card, "cmm-card-interactive");

        let info_col = gtk::Box::new(gtk::Orientation::Vertical, 3);
        let top_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let name_lbl = gtk::Label::new(Some(&svc.name));
        add_class(&name_lbl, "cmm-card-title");
        let badge = gtk::Label::new(Some(if !svc.running {
            "Offline"
        } else if svc.busy {
            "Generating"
        } else {
            "Running"
        }));
        add_class(&badge, "cmm-pill");
        set_pill_style(
            &badge,
            if !svc.running {
                "pill-muted"
            } else if svc.busy {
                "pill-amber"
            } else {
                "pill-green"
            },
        );
        top_row.pack_start(&name_lbl, false, false, 0);
        top_row.pack_start(&badge, false, false, 0);
        if svc.vram_reported > 0 {
            let vpill = gtk::Label::new(Some(&format!("VRAM {}", format_bytes(svc.vram_reported))));
            add_class(&vpill, "cmm-pill");
            add_class(&vpill, "pill-rose");
            top_row.pack_start(&vpill, false, false, 0);
        }

        let sub_lbl = gtk::Label::new(Some(&svc.summary));
        sub_lbl.set_xalign(0.0);
        sub_lbl.set_ellipsize(gtk::pango::EllipsizeMode::End);
        add_class(&sub_lbl, "cmm-card-sub");

        info_col.pack_start(&top_row, false, false, 0);
        info_col.pack_start(&sub_lbl, false, false, 0);
        card.pack_start(&info_col, true, true, 0);

        let btn_box = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        btn_box.set_valign(gtk::Align::Center);

        if svc.can_unload {
            let unload_btn = gtk::Button::with_label(if svc.busy && svc.service_id == "comfyui" {
                "Queue Unload"
            } else {
                "Unload Models"
            });
            add_class(&unload_btn, "cmm-action-accent");
            let u = ui.clone();
            let sid = svc.service_id.clone();
            let url = svc.url.clone();
            unload_btn.connect_clicked(move |_| {
                let s = sid.clone();
                let u_str = url.clone();
                run_bg_action(&u, "Unloading models...", move || match s.as_str() {
                    "comfyui" => cleaner::unload_comfyui(&u_str, false),
                    "ollama" => cleaner::unload_ollama(&u_str),
                    "a1111" => cleaner::unload_a1111(&u_str),
                    "lmstudio" => cleaner::unload_lmstudio(),
                    _ => cleaner::dump_all_ai_models(None),
                });
            });
            btn_box.pack_start(&unload_btn, false, false, 0);

            if svc.busy && svc.service_id == "comfyui" {
                let int_btn = gtk::Button::with_label("Interrupt & Unload");
                add_class(&int_btn, "cmm-action-danger");
                let u = ui.clone();
                let url = svc.url.clone();
                int_btn.connect_clicked(move |_| {
                    let u_str = url.clone();
                    run_bg_action(&u, "Interrupting ComfyUI...", move || {
                        cleaner::unload_comfyui(&u_str, true)
                    });
                });
                btn_box.pack_start(&int_btn, false, false, 0);
            }
        }

        if svc.can_restart && svc.service_id == "comfyui" {
            let restart_btn = gtk::Button::with_label("Restart");
            add_class(&restart_btn, "cmm-action-sm");
            let u = ui.clone();
            restart_btn.connect_clicked(move |_| {
                run_bg_action(&u, "Restarting ComfyUI...", || {
                    cleaner::stop_or_restart_comfyui(true)
                });
            });
            btn_box.pack_start(&restart_btn, false, false, 0);
        }

        if svc.can_stop {
            let stop_btn = gtk::Button::with_label("Stop");
            add_class(&stop_btn, "cmm-action-danger");
            let u = ui.clone();
            let sid = svc.service_id.clone();
            let pids = svc.pids.clone();
            let sname = svc.name.clone();
            stop_btn.connect_clicked(move |_| {
                let s = sid.clone();
                let p = pids.clone();
                let n = sname.clone();
                run_bg_action(&u, "Stopping service...", move || {
                    if s == "comfyui" {
                        cleaner::stop_or_restart_comfyui(false)
                    } else if s == "ollama" {
                        cleaner::stop_ollama_service(&p)
                    } else {
                        cleaner::stop_pids(&p, &n, false)
                    }
                });
            });
            btn_box.pack_start(&stop_btn, false, false, 0);
        }

        card.pack_end(&btn_box, false, false, 0);
        ui.models_list_box.pack_start(&card, false, false, 0);
    }

    ui.models_list_box.show_all();
}

fn apply_junk_report(ui: &Rc<AppUi>, report: JunkScanReport) {
    ui.junk_rescan_btn.set_sensitive(true);
    let selected = ui.junk_selected.borrow().clone();
    let sel_bytes: u64 = report
        .categories
        .iter()
        .filter(|c| selected.contains(&c.kind))
        .map(|c| c.bytes)
        .sum();

    ui.tile_junk_val.set_text(&format_bytes(report.total_bytes));
    ui.tile_junk_sub.set_text(&format!(
        "{} safe caches selected · {} files",
        format_bytes(sel_bytes),
        report.total_files
    ));

    if report.total_bytes >= 1024 * 1024 {
        ui.nav_junk_count
            .set_text(&format_bytes_short(report.total_bytes));
        add_class(&ui.nav_junk_count, "count-green");
        ui.nav_junk_count.show();
    } else {
        ui.nav_junk_count.hide();
    }

    *ui.junk_report.borrow_mut() = report;
    rebuild_junk_ui(ui);
}

fn update_junk_selected_summary(ui: &Rc<AppUi>) {
    let report = ui.junk_report.borrow();
    let selected = ui.junk_selected.borrow();
    let sel_bytes: u64 = report
        .categories
        .iter()
        .filter(|c| selected.contains(&c.kind))
        .map(|c| c.bytes)
        .sum();
    let sel_files: u64 = report
        .categories
        .iter()
        .filter(|c| selected.contains(&c.kind))
        .map(|c| c.file_count)
        .sum();

    ui.junk_total_lbl.set_text(&format!(
        "Total Found: {}  ·  Selected to Clean: {} ({} files)",
        format_bytes(report.total_bytes),
        format_bytes(sel_bytes),
        sel_files
    ));
    ui.junk_clean_btn.set_label(&format!("Clean {}", format_bytes(sel_bytes)));
}

fn rebuild_junk_ui(ui: &Rc<AppUi>) {
    for child in ui.junk_list_box.children() {
        ui.junk_list_box.remove(&child);
    }

    let cats: Vec<JunkCategory> = ui.junk_report.borrow().categories.clone();
    let selected = ui.junk_selected.borrow().clone();

    for cat in cats {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        add_class(&row, "cmm-row");

        let chk = gtk::CheckButton::new();
        chk.set_active(selected.contains(&cat.kind));
        chk.set_valign(gtk::Align::Center);
        {
            let u = ui.clone();
            let kind = cat.kind.clone();
            chk.connect_toggled(move |cb| {
                {
                    let mut sel = u.junk_selected.borrow_mut();
                    if cb.is_active() {
                        if !sel.contains(&kind) {
                            sel.push(kind.clone());
                        }
                    } else {
                        sel.retain(|k| k != &kind);
                    }
                }
                update_junk_selected_summary(&u);
            });
        }

        let col = gtk::Box::new(gtk::Orientation::Vertical, 2);
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let title_lbl = gtk::Label::new(Some(&cat.title));
        title_lbl.set_xalign(0.0);
        add_class(&title_lbl, "cmm-card-title");
        top.pack_start(&title_lbl, false, false, 0);

        if cat.requires_admin {
            let adm = gtk::Label::new(Some("Admin"));
            add_class(&adm, "cmm-pill");
            add_class(&adm, "pill-amber");
            top.pack_start(&adm, false, false, 0);
        }

        let sub_lbl = gtk::Label::new(Some(&cat.subtitle));
        sub_lbl.set_xalign(0.0);
        sub_lbl.set_ellipsize(gtk::pango::EllipsizeMode::End);
        add_class(&sub_lbl, "cmm-card-sub");

        col.pack_start(&top, false, false, 0);
        col.pack_start(&sub_lbl, false, false, 0);

        let right = gtk::Box::new(gtk::Orientation::Vertical, 2);
        right.set_valign(gtk::Align::Center);
        let size_lbl = gtk::Label::new(Some(&format_bytes(cat.bytes)));
        size_lbl.set_xalign(1.0);
        add_class(&size_lbl, "cmm-small-val");
        let files_lbl = gtk::Label::new(Some(&format!("{} files", cat.file_count)));
        files_lbl.set_xalign(1.0);
        add_class(&files_lbl, "cmm-card-sub");
        right.pack_start(&size_lbl, false, false, 0);
        right.pack_start(&files_lbl, false, false, 0);

        row.pack_start(&chk, false, false, 0);
        row.pack_start(&col, true, true, 0);
        row.pack_end(&right, false, false, 2);

        ui.junk_list_box.pack_start(&row, false, false, 0);
    }

    update_junk_selected_summary(ui);
    ui.junk_list_box.show_all();
}

fn procs_fingerprint(procs: &[ProcessMemInfo], show_all: bool) -> String {
    let mut fp = format!("{show_all}|");
    for p in procs {
        fp.push_str(&format!(
            "{}:{}:{}:{}:{}|",
            p.pid,
            p.vram_bytes / (4 * 1024 * 1024),
            p.gtt_bytes / (4 * 1024 * 1024),
            p.ram_bytes / (16 * 1024 * 1024),
            p.state
        ));
    }
    fp
}

fn rebuild_processes_ui(ui: &Rc<AppUi>) {
    let show_all = *ui.show_desktop_procs.borrow();
    let all_procs = ui.last_processes.borrow().clone();
    let filtered: Vec<ProcessMemInfo> = all_procs
        .into_iter()
        .filter(|p| show_all || p.is_ai || !p.is_protected)
        .take(30)
        .collect();

    let fp = procs_fingerprint(&filtered, show_all);
    if *ui.last_procs_fp.borrow() == fp {
        return;
    }
    *ui.last_procs_fp.borrow_mut() = fp;

    // Preserve vertical scroll position so the user never loses their place
    let saved_scroll = ui.procs_scroll.vadjustment().value();

    for child in ui.procs_list_box.children() {
        ui.procs_list_box.remove(&child);
    }

    if !filtered.is_empty() {
        ui.nav_procs_count.set_text(&filtered.len().to_string());
        ui.nav_procs_count.show();
    } else {
        ui.nav_procs_count.hide();
    }

    ui.procs_count_lbl.set_text(&format!(
        "{} process(es) shown · Desktop/compositor processes are always protected",
        filtered.len()
    ));

    if filtered.is_empty() {
        let empty = make_card(4);
        let t = gtk::Label::new(Some("No AI or user GPU processes running"));
        t.set_xalign(0.0);
        add_class(&t, "cmm-card-title");
        let s = gtk::Label::new(Some(
            "Start ComfyUI, Ollama, or another GPU app — or toggle 'Show desktop GPU apps' above to view system compositor VRAM."
        ));
        s.set_xalign(0.0);
        s.set_line_wrap(true);
        add_class(&s, "cmm-card-sub");
        empty.pack_start(&t, false, false, 0);
        empty.pack_start(&s, false, false, 0);
        ui.procs_list_box.pack_start(&empty, false, false, 0);
        ui.procs_list_box.show_all();
        return;
    }

    for proc_info in filtered {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        add_class(&row, "cmm-row");
        row.set_tooltip_text(Some(&proc_info.cmdline));

        let left = gtk::Box::new(gtk::Orientation::Vertical, 2);
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let name_lbl = gtk::Label::new(Some(&proc_info.display_name));
        name_lbl.set_xalign(0.0);
        name_lbl.set_ellipsize(gtk::pango::EllipsizeMode::End);
        add_class(&name_lbl, "cmm-card-title");
        top.pack_start(&name_lbl, false, false, 0);

        if proc_info.is_ai && !proc_info.ai_tag.is_empty() {
            let tag = gtk::Label::new(Some(&proc_info.ai_tag));
            add_class(&tag, "cmm-pill");
            add_class(&tag, "pill-purple");
            top.pack_start(&tag, false, false, 0);
        }

        let meta_lbl = gtk::Label::new(Some(&format!(
            "PID {} · RAM {}{}",
            proc_info.pid,
            format_bytes(proc_info.ram_bytes),
            if proc_info.state == 'D' { " · Stuck (D-state)" } else { "" }
        )));
        meta_lbl.set_xalign(0.0);
        add_class(&meta_lbl, "cmm-card-sub");

        left.pack_start(&top, false, false, 0);
        left.pack_start(&meta_lbl, false, false, 0);
        row.pack_start(&left, true, true, 0);

        // GPU Memory badges
        let mem_box = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        mem_box.set_valign(gtk::Align::Center);
        if proc_info.vram_bytes > 0 {
            let vp = gtk::Label::new(Some(&format!("VRAM {}", format_bytes(proc_info.vram_bytes))));
            add_class(&vp, "cmm-pill");
            add_class(&vp, "pill-rose");
            mem_box.pack_start(&vp, false, false, 0);
        }
        if proc_info.gtt_bytes > 1024 * 1024 {
            let gp = gtk::Label::new(Some(&format!("GTT {}", format_bytes(proc_info.gtt_bytes))));
            add_class(&gp, "cmm-pill");
            add_class(&gp, "pill-cyan");
            mem_box.pack_start(&gp, false, false, 0);
        }

        if proc_info.is_protected {
            let prot = gtk::Label::new(Some("Protected"));
            add_class(&prot, "cmm-pill");
            add_class(&prot, "pill-muted");
            mem_box.pack_start(&prot, false, false, 0);
        } else {
            let stop_btn = gtk::Button::with_label("Stop");
            add_class(&stop_btn, "cmm-action-danger");
            let u = ui.clone();
            let pid = proc_info.pid;
            let label = proc_info.display_name.clone();
            stop_btn.connect_clicked(move |_| {
                let l = label.clone();
                run_bg_action(&u, "Stopping process...", move || {
                    cleaner::stop_pids(&[pid], &l, false)
                });
            });
            mem_box.pack_start(&stop_btn, false, false, 0);
        }

        row.pack_end(&mem_box, false, false, 0);
        ui.procs_list_box.pack_start(&row, false, false, 0);
    }

    ui.procs_list_box.show_all();
    let vadj = ui.procs_scroll.vadjustment();
    glib::idle_add_local_once(move || {
        vadj.set_value(saved_scroll);
    });
}
