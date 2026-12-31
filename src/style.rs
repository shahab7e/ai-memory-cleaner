//! CleanMyMac-inspired Velvet Twilight CSS theme (100% valid GTK 3.24 CSS).

pub const APP_CSS: &str = r#"
/* === Velvet Twilight Canvas (CleanMyMac Smart Care inspired) === */
window.cmm-window {
    background-color: #141226;
    background-image:
        radial-gradient(ellipse at 78% 14%, rgba(236, 72, 153, 0.24) 0%, rgba(236, 72, 153, 0.0) 52%),
        radial-gradient(ellipse at 18% 88%, rgba(56, 189, 248, 0.17) 0%, rgba(56, 189, 248, 0.0) 52%),
        linear-gradient(145deg, #131126 0%, #1e1434 48%, #12182b 100%);
    color: #f4f3fa;
}

headerbar.cmm-header {
    background-color: rgba(15, 13, 29, 0.78);
    background-image: none;
    border-bottom: 1px solid rgba(255, 255, 255, 0.08);
    box-shadow: none;
    color: #f4f3fa;
    padding: 4px 10px;
}

headerbar.cmm-header .title {
    color: #ffffff;
    font-weight: 800;
    font-size: 13.5px;
}

headerbar.cmm-header .subtitle {
    color: rgba(226, 224, 248, 0.62);
    font-size: 11px;
}

headerbar.cmm-header button {
    background-color: rgba(255, 255, 255, 0.08);
    background-image: none;
    border: 1px solid rgba(255, 255, 255, 0.12);
    border-radius: 10px;
    color: #efeeff;
    box-shadow: none;
    text-shadow: none;
    padding: 4px 10px;
    min-height: 28px;
}

headerbar.cmm-header button:hover {
    background-color: rgba(255, 255, 255, 0.15);
    border-color: rgba(255, 255, 255, 0.22);
}

headerbar.cmm-header button.active-pill {
    background-image: linear-gradient(135deg, rgba(236, 72, 153, 0.50), rgba(139, 92, 246, 0.50));
    border-color: rgba(244, 114, 182, 0.60);
    color: #ffffff;
}

/* === Left Sidebar Navigation Rail === */
.cmm-sidebar {
    background-color: rgba(10, 9, 22, 0.62);
    border-right: 1px solid rgba(255, 255, 255, 0.08);
    padding: 12px 10px;
}

.cmm-sidebar-section {
    font-size: 10px;
    font-weight: 700;
    color: rgba(215, 212, 242, 0.48);
    margin: 4px 10px 6px 10px;
}

button.cmm-nav-btn {
    background-color: transparent;
    background-image: none;
    border: 1px solid transparent;
    border-radius: 12px;
    padding: 7px 10px;
    color: rgba(240, 238, 252, 0.80);
    font-weight: 600;
    font-size: 13px;
    box-shadow: none;
    text-shadow: none;
}

button.cmm-nav-btn:hover {
    background-color: rgba(255, 255, 255, 0.07);
    color: #ffffff;
}

button.cmm-nav-btn.nav-active {
    background-image: linear-gradient(135deg, rgba(255, 255, 255, 0.14), rgba(255, 255, 255, 0.07));
    border: 1px solid rgba(255, 255, 255, 0.16);
    color: #ffffff;
    box-shadow: 0 4px 14px rgba(0, 0, 0, 0.22);
}

/* Vibrant CleanMyMac module icon badges */
.cmm-icon-badge {
    min-width: 28px;
    min-height: 28px;
    border-radius: 8px;
    color: #ffffff;
    box-shadow: 0 3px 10px rgba(0, 0, 0, 0.30);
}

.badge-smart {
    background-image: linear-gradient(135deg, #ff4f8b 0%, #9b5cff 100%);
}

.badge-monitor {
    background-image: linear-gradient(135deg, #2dd4bf 0%, #3b82f6 100%);
}

.badge-models {
    background-image: linear-gradient(135deg, #a855f7 0%, #ec4899 100%);
}

.badge-junk {
    background-image: linear-gradient(135deg, #10b981 0%, #06b6d4 100%);
}

.badge-procs {
    background-image: linear-gradient(135deg, #fb923c 0%, #f43f5e 100%);
}

.cmm-nav-count {
    font-size: 10.5px;
    font-weight: 700;
    padding: 2px 7px;
    border-radius: 999px;
    background-color: rgba(255, 255, 255, 0.11);
    color: #e9e7ff;
}

.cmm-nav-count.count-active {
    background-image: linear-gradient(135deg, rgba(236, 72, 153, 0.72), rgba(139, 92, 246, 0.72));
    color: #ffffff;
}

.cmm-nav-count.count-green {
    background-color: rgba(16, 185, 129, 0.28);
    color: #6ee7b7;
}

/* === Frosted Glass Cards === */
.cmm-card {
    background-color: rgba(255, 255, 255, 0.058);
    border: 1px solid rgba(255, 255, 255, 0.10);
    border-radius: 16px;
    padding: 13px 15px;
}

.cmm-card-interactive,
button.cmm-card-interactive {
    background-color: rgba(255, 255, 255, 0.055);
    background-image: none;
    border: 1px solid rgba(255, 255, 255, 0.10);
    border-radius: 15px;
    padding: 12px 14px;
    box-shadow: none;
    text-shadow: none;
}

.cmm-card-interactive:hover,
button.cmm-card-interactive:hover {
    background-color: rgba(255, 255, 255, 0.088);
    border-color: rgba(255, 255, 255, 0.18);
}

.cmm-sidebar-meter {
    background-color: rgba(255, 255, 255, 0.048);
    border: 1px solid rgba(255, 255, 255, 0.085);
    border-radius: 13px;
    padding: 10px 11px;
}

.cmm-mini-card {
    background-color: rgba(255, 255, 255, 0.055);
    border: 1px solid rgba(255, 255, 255, 0.09);
    border-radius: 13px;
    padding: 10px 12px;
}

/* === Typography === */
.cmm-page-title {
    font-size: 21px;
    font-weight: 800;
    color: #ffffff;
}

.cmm-page-subtitle {
    font-size: 12px;
    color: rgba(226, 224, 248, 0.64);
}

.cmm-card-title {
    font-size: 13px;
    font-weight: 700;
    color: #f6f5ff;
}

.cmm-card-value {
    font-size: 19px;
    font-weight: 800;
    color: #ffffff;
}

.cmm-card-sub {
    font-size: 11.5px;
    color: rgba(222, 220, 245, 0.64);
}

.cmm-small-val {
    font-size: 12px;
    font-weight: 700;
    color: #f3f2ff;
}

.cmm-mono {
    font-family: monospace;
    font-size: 11.5px;
}

/* === Status Pills === */
.cmm-pill {
    font-size: 10.5px;
    font-weight: 700;
    padding: 2px 9px;
    border-radius: 999px;
}

.pill-green {
    background-color: rgba(52, 211, 153, 0.18);
    color: #6ee7b7;
    border: 1px solid rgba(52, 211, 153, 0.36);
}

.pill-amber {
    background-color: rgba(251, 191, 36, 0.18);
    color: #fcd34d;
    border: 1px solid rgba(251, 191, 36, 0.38);
}

.pill-rose {
    background-color: rgba(244, 63, 94, 0.22);
    color: #fda4af;
    border: 1px solid rgba(244, 63, 94, 0.44);
}

.pill-purple {
    background-color: rgba(168, 85, 247, 0.22);
    color: #d8b4fe;
    border: 1px solid rgba(168, 85, 247, 0.40);
}

.pill-cyan {
    background-color: rgba(56, 189, 248, 0.18);
    color: #7dd3fc;
    border: 1px solid rgba(56, 189, 248, 0.36);
}

.pill-muted {
    background-color: rgba(255, 255, 255, 0.08);
    color: rgba(226, 224, 248, 0.65);
    border: 1px solid rgba(255, 255, 255, 0.11);
}

/* === Iconic CleanMyMac Pill Action Buttons === */
button.cmm-hero-btn {
    background-image: linear-gradient(135deg, #ff4f8b 0%, #c048ff 55%, #7c5cff 100%);
    background-color: #c048ff;
    color: #ffffff;
    font-weight: 800;
    font-size: 13.5px;
    border-radius: 999px;
    border: 1px solid rgba(255, 255, 255, 0.28);
    padding: 9px 24px;
    min-height: 42px;
    box-shadow: 0 8px 22px rgba(217, 70, 239, 0.35);
    text-shadow: none;
}

button.cmm-hero-btn:hover {
    background-image: linear-gradient(135deg, #ff6499 0%, #cc5eff 55%, #8d70ff 100%);
    box-shadow: 0 10px 26px rgba(236, 72, 153, 0.46);
}

button.cmm-hero-btn:disabled {
    opacity: 0.50;
}

button.cmm-pill-btn {
    background-color: rgba(255, 255, 255, 0.09);
    background-image: none;
    color: #f4f3ff;
    font-weight: 700;
    font-size: 12.5px;
    border-radius: 999px;
    border: 1px solid rgba(255, 255, 255, 0.16);
    padding: 8px 16px;
    min-height: 38px;
    box-shadow: none;
    text-shadow: none;
}

button.cmm-pill-btn:hover {
    background-color: rgba(255, 255, 255, 0.16);
    border-color: rgba(255, 255, 255, 0.28);
}

button.cmm-pill-btn:disabled {
    opacity: 0.45;
}

button.cmm-action-sm {
    background-color: rgba(255, 255, 255, 0.09);
    background-image: none;
    color: #f4f3ff;
    font-weight: 600;
    font-size: 11.5px;
    border-radius: 999px;
    border: 1px solid rgba(255, 255, 255, 0.15);
    padding: 4px 12px;
    min-height: 26px;
    box-shadow: none;
    text-shadow: none;
}

button.cmm-action-sm:hover {
    background-color: rgba(255, 255, 255, 0.18);
}

button.cmm-action-accent {
    background-image: linear-gradient(135deg, rgba(236, 72, 153, 0.78), rgba(139, 92, 246, 0.78));
    background-color: #a855f7;
    color: #ffffff;
    font-weight: 700;
    font-size: 11.5px;
    border-radius: 999px;
    border: 1px solid rgba(255, 255, 255, 0.22);
    padding: 4px 13px;
    min-height: 26px;
    box-shadow: none;
    text-shadow: none;
}

button.cmm-action-accent:hover {
    background-image: linear-gradient(135deg, rgba(244, 114, 182, 0.90), rgba(167, 139, 250, 0.90));
}

button.cmm-action-green {
    background-image: linear-gradient(135deg, rgba(16, 185, 129, 0.80), rgba(6, 182, 212, 0.80));
    background-color: #10b981;
    color: #ffffff;
    font-weight: 700;
    font-size: 12px;
    border-radius: 999px;
    border: 1px solid rgba(255, 255, 255, 0.22);
    padding: 6px 16px;
    min-height: 32px;
    box-shadow: none;
    text-shadow: none;
}

button.cmm-action-green:hover {
    background-image: linear-gradient(135deg, rgba(52, 211, 153, 0.90), rgba(34, 211, 238, 0.90));
}

button.cmm-action-danger {
    background-color: rgba(244, 63, 94, 0.18);
    background-image: none;
    color: #fda4af;
    font-weight: 700;
    font-size: 11.5px;
    border-radius: 999px;
    border: 1px solid rgba(244, 63, 94, 0.38);
    padding: 4px 12px;
    min-height: 26px;
    box-shadow: none;
    text-shadow: none;
}

button.cmm-action-danger:hover {
    background-color: rgba(244, 63, 94, 0.36);
    color: #ffffff;
}

/* === Progress Bars === */
progressbar.cmm-bar trough {
    min-height: 7px;
    border-radius: 999px;
    background-color: rgba(255, 255, 255, 0.10);
    border: none;
}

progressbar.cmm-bar progress {
    min-height: 7px;
    border-radius: 999px;
    border: none;
}

progressbar.bar-vram progress {
    background-image: linear-gradient(90deg, #ff4f8b, #a855f7);
}

progressbar.bar-ram progress {
    background-image: linear-gradient(90deg, #2dd4bf, #38bdf8);
}

progressbar.bar-gtt progress {
    background-image: linear-gradient(90deg, #818cf8, #c084fc);
}

progressbar.bar-warn progress {
    background-image: linear-gradient(90deg, #fbbf24, #fb923c);
}

progressbar.bar-hot progress {
    background-image: linear-gradient(90deg, #fb7185, #f43f5e);
}

/* === Result Banner === */
.cmm-result-banner {
    background-image: linear-gradient(135deg, rgba(52, 211, 153, 0.18), rgba(45, 212, 191, 0.10));
    border: 1px solid rgba(52, 211, 153, 0.38);
    border-radius: 13px;
    padding: 9px 14px;
}

.cmm-result-banner.banner-warn {
    background-image: linear-gradient(135deg, rgba(251, 191, 36, 0.18), rgba(251, 146, 60, 0.10));
    border-color: rgba(251, 191, 36, 0.40);
}

/* === Lists & Rows === */
.cmm-row {
    background-color: rgba(255, 255, 255, 0.048);
    border: 1px solid rgba(255, 255, 255, 0.085);
    border-radius: 13px;
    padding: 9px 13px;
}

.cmm-row:hover {
    background-color: rgba(255, 255, 255, 0.08);
}

.cmm-live-dot {
    color: #34d399;
    font-size: 11px;
    font-weight: 700;
}

.cmm-paused-dot {
    color: #fbbf24;
    font-size: 11px;
    font-weight: 700;
}

scrolledwindow, viewport {
    background-color: transparent;
}

scrollbar slider {
    background-color: rgba(255, 255, 255, 0.20);
    border-radius: 999px;
    min-width: 5px;
}

scrollbar slider:hover {
    background-color: rgba(255, 255, 255, 0.35);
}

checkbutton check {
    background-color: rgba(255, 255, 255, 0.08);
    background-image: none;
    border: 1px solid rgba(255, 255, 255, 0.26);
    border-radius: 5px;
    min-width: 17px;
    min-height: 17px;
}

checkbutton check:checked {
    background-image: linear-gradient(135deg, #10b981, #06b6d4);
    border-color: rgba(52, 211, 153, 0.70);
    color: #ffffff;
}

switch {
    background-color: rgba(255, 255, 255, 0.14);
    border-radius: 999px;
    border: 1px solid rgba(255, 255, 255, 0.16);
}

switch:checked {
    background-image: linear-gradient(135deg, #ec4899, #8b5cf6);
    border-color: rgba(244, 114, 182, 0.50);
}
"#;
