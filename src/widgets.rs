//! Custom anti-aliased Cairo widgets: HeroMemoryOrb, MiniRingGauge, and RealtimeSparklineChart.
//! Designed for near-zero idle CPU usage (only animates while easing values or cleaning).

use std::cell::RefCell;
use std::collections::VecDeque;
use std::f64::consts::PI;
use std::rc::Rc;
use std::time::Duration;

use gtk::cairo::{Context, FontSlant, FontWeight, LineCap, LineJoin, LinearGradient, RadialGradient};
use gtk::glib;
use gtk::prelude::*;

fn health_gradient(pct: f64, kind: &str) -> ((f64, f64, f64), (f64, f64, f64)) {
    if pct >= 85.0 {
        ((0.98, 0.44, 0.52), (0.96, 0.25, 0.37)) // coral -> crimson
    } else if pct >= 68.0 {
        ((0.98, 0.75, 0.14), (0.98, 0.57, 0.24)) // amber -> orange
    } else if kind == "vram" {
        ((1.00, 0.31, 0.55), (0.66, 0.33, 0.97)) // CleanMyMac magenta -> violet
    } else {
        ((0.18, 0.83, 0.75), (0.22, 0.74, 0.97)) // emerald mint -> sky cyan
    }
}

struct OrbState {
    vram_curr: f64,
    ram_curr: f64,
    vram_target: f64,
    ram_target: f64,
    headline: String,
    subtext: String,
    has_gpu: bool,
    busy: bool,
    phase: f64,
    animating: bool,
}

#[derive(Clone)]
pub struct HeroMemoryOrb {
    pub widget: gtk::DrawingArea,
    state: Rc<RefCell<OrbState>>,
}

impl HeroMemoryOrb {
    pub fn new(size: i32) -> Self {
        let area = gtk::DrawingArea::new();
        area.set_size_request(size, size);
        area.set_halign(gtk::Align::Center);
        area.set_valign(gtk::Align::Center);

        let state = Rc::new(RefCell::new(OrbState {
            vram_curr: 0.0,
            ram_curr: 0.0,
            vram_target: 0.0,
            ram_target: 0.0,
            headline: "Scanning...".into(),
            subtext: String::new(),
            has_gpu: true,
            busy: false,
            phase: 0.0,
            animating: false,
        }));

        let st_draw = state.clone();
        area.connect_draw(move |w, cr| {
            let alloc = w.allocation();
            let s = st_draw.borrow();
            draw_hero_orb(cr, alloc.width() as f64, alloc.height() as f64, &s);
            glib::Propagation::Proceed
        });

        Self {
            widget: area,
            state,
        }
    }

    pub fn set_metrics(&self, vram_pct: f64, ram_pct: f64, headline: &str, subtext: &str, has_gpu: bool) {
        {
            let mut s = self.state.borrow_mut();
            s.vram_target = vram_pct.clamp(0.0, 100.0);
            s.ram_target = ram_pct.clamp(0.0, 100.0);
            s.headline = headline.to_string();
            s.subtext = subtext.to_string();
            s.has_gpu = has_gpu;
        }
        self.ensure_animating();
        self.widget.queue_draw();
    }

    pub fn set_busy(&self, busy: bool, label: Option<&str>) {
        {
            let mut s = self.state.borrow_mut();
            s.busy = busy;
            if let Some(t) = label {
                s.subtext = t.to_string();
            }
        }
        if busy {
            self.ensure_animating();
        }
        self.widget.queue_draw();
    }

    /// Runs a lightweight ~30fps animation timer ONLY while busy or smoothly easing to a new value,
    /// stopping itself completely once settled so idle CPU usage stays ~0%.
    fn ensure_animating(&self) {
        let already = self.state.borrow().animating;
        if already {
            return;
        }
        self.state.borrow_mut().animating = true;
        let st = self.state.clone();
        let area = self.widget.clone();
        glib::timeout_add_local(Duration::from_millis(33), move || {
            let mut s = st.borrow_mut();
            s.vram_curr += (s.vram_target - s.vram_curr) * 0.24;
            s.ram_curr += (s.ram_target - s.ram_curr) * 0.24;
            if s.busy {
                s.phase = (s.phase + 0.14) % (2.0 * PI);
            }
            area.queue_draw();

            let settled = !s.busy
                && (s.vram_target - s.vram_curr).abs() < 0.12
                && (s.ram_target - s.ram_curr).abs() < 0.12;
            if settled {
                s.vram_curr = s.vram_target;
                s.ram_curr = s.ram_target;
                s.animating = false;
                glib::ControlFlow::Break
            } else {
                glib::ControlFlow::Continue
            }
        });
    }
}

fn draw_ring(
    cr: &Context,
    cx: f64,
    cy: f64,
    r: f64,
    line_width: f64,
    pct: f64,
    kind: &str,
    spinning: bool,
    spin_offset: f64,
) {
    cr.set_line_width(line_width);
    cr.set_line_cap(LineCap::Round);
    cr.set_source_rgba(1.0, 1.0, 1.0, 0.085);
    cr.arc(cx, cy, r, 0.0, 2.0 * PI);
    let _ = cr.stroke();

    let (c1, c2) = health_gradient(pct, kind);
    let grad = LinearGradient::new(cx - r, cy - r, cx + r, cy + r);
    grad.add_color_stop_rgba(0.0, c1.0, c1.1, c1.2, 0.98);
    grad.add_color_stop_rgba(1.0, c2.0, c2.1, c2.2, 0.98);
    let _ = cr.set_source(&grad);

    let start = -PI / 2.0;
    if spinning {
        let a0 = start + spin_offset;
        cr.arc(cx, cy, r, a0, a0 + PI * 0.85);
    } else {
        let frac = (pct / 100.0).clamp(0.015, 1.0);
        cr.arc(cx, cy, r, start, start + frac * 2.0 * PI);
    }
    let _ = cr.stroke();
}

fn draw_hero_orb(cr: &Context, width: f64, height: f64, s: &OrbState) {
    let cx = width / 2.0;
    let cy = height / 2.0;
    let radius = (width.min(height) / 2.0 - 12.0).max(20.0);

    let peak = if s.has_gpu {
        s.vram_curr.max(s.ram_curr)
    } else {
        s.ram_curr
    };
    let (c1, c2) = health_gradient(peak, "vram");

    // 1. Ambient atmospheric aura
    let aura = RadialGradient::new(cx, cy, radius * 0.25, cx, cy, radius + 12.0);
    aura.add_color_stop_rgba(0.0, c1.0, c1.1, c1.2, 0.24);
    aura.add_color_stop_rgba(0.65, c2.0, c2.1, c2.2, 0.12);
    aura.add_color_stop_rgba(1.0, c2.0, c2.1, c2.2, 0.0);
    let _ = cr.set_source(&aura);
    cr.arc(cx, cy, radius + 12.0, 0.0, 2.0 * PI);
    let _ = cr.fill();

    // 2. Inner dark glass disc
    let inner_r = (radius - 26.0).max(12.0);
    let disc = RadialGradient::new(
        cx - inner_r * 0.25,
        cy - inner_r * 0.30,
        inner_r * 0.08,
        cx,
        cy,
        inner_r,
    );
    disc.add_color_stop_rgba(0.0, 0.22, 0.16, 0.38, 0.94);
    disc.add_color_stop_rgba(1.0, 0.09, 0.08, 0.19, 0.97);
    let _ = cr.set_source(&disc);
    cr.arc(cx, cy, inner_r, 0.0, 2.0 * PI);
    let _ = cr.fill();

    cr.set_source_rgba(1.0, 1.0, 1.0, 0.13);
    cr.set_line_width(1.2);
    cr.arc(cx, cy, inner_r, 0.0, 2.0 * PI);
    let _ = cr.stroke();

    // 3. Outer ring (VRAM) + Inner ring (RAM)
    draw_ring(
        cr,
        cx,
        cy,
        radius - 4.0,
        10.5,
        if s.has_gpu { s.vram_curr } else { s.ram_curr },
        if s.has_gpu { "vram" } else { "ram" },
        s.busy,
        s.phase,
    );
    draw_ring(
        cr,
        cx,
        cy,
        radius - 18.0,
        7.5,
        s.ram_curr,
        "ram",
        s.busy,
        -s.phase * 1.25,
    );

    // 4. Center text
    let main_txt = if s.busy {
        "Cleaning...".to_string()
    } else {
        format!(
            "{:.0}%",
            if s.has_gpu { s.vram_curr } else { s.ram_curr }
        )
    };
    let head_txt = if s.busy {
        "Freeing Memory".to_string()
    } else {
        s.headline.clone()
    };

    cr.select_font_face("Sans", FontSlant::Normal, FontWeight::Bold);
    cr.set_font_size(if s.busy { 18.0 } else { 34.0 });
    if let Ok(ext) = cr.text_extents(&main_txt) {
        cr.set_source_rgba(1.0, 1.0, 1.0, 0.98);
        cr.move_to(cx - ext.width() / 2.0 - ext.x_bearing(), cy - 3.0);
        let _ = cr.show_text(&main_txt);
    }

    cr.set_font_size(11.5);
    if let Ok(ext) = cr.text_extents(&head_txt) {
        cr.set_source_rgba(0.92, 0.90, 1.0, 0.88);
        cr.move_to(cx - ext.width() / 2.0 - ext.x_bearing(), cy + 17.0);
        let _ = cr.show_text(&head_txt);
    }

    if !s.subtext.is_empty() {
        cr.select_font_face("Sans", FontSlant::Normal, FontWeight::Normal);
        cr.set_font_size(10.0);
        if let Ok(ext) = cr.text_extents(&s.subtext) {
            cr.set_source_rgba(0.84, 0.82, 0.96, 0.65);
            cr.move_to(cx - ext.width() / 2.0 - ext.x_bearing(), cy + 33.0);
            let _ = cr.show_text(&s.subtext);
        }
    }
}

// === MiniRingGauge (CleanMyMac Menu Compact HUD) ===

struct MiniRingState {
    label: String,
    kind: String,
    pct: f64,
    value_text: String,
}

#[derive(Clone)]
pub struct MiniRingGauge {
    pub widget: gtk::DrawingArea,
    state: Rc<RefCell<MiniRingState>>,
}

impl MiniRingGauge {
    pub fn new(label: &str, kind: &str, size: i32) -> Self {
        let area = gtk::DrawingArea::new();
        area.set_size_request(size, size);
        let state = Rc::new(RefCell::new(MiniRingState {
            label: label.to_string(),
            kind: kind.to_string(),
            pct: 0.0,
            value_text: "0 GiB".to_string(),
        }));

        let st = state.clone();
        area.connect_draw(move |w, cr| {
            let alloc = w.allocation();
            let s = st.borrow();
            let cx = alloc.width() as f64 / 2.0;
            let cy = alloc.height() as f64 / 2.0;
            let r = (alloc.width().min(alloc.height()) as f64 / 2.0 - 9.0).max(12.0);

            draw_ring(cr, cx, cy, r, 8.0, s.pct, &s.kind, false, 0.0);

            cr.select_font_face("Sans", FontSlant::Normal, FontWeight::Bold);
            cr.set_font_size(9.5);
            if let Ok(ext) = cr.text_extents(&s.label) {
                cr.set_source_rgba(0.86, 0.85, 0.98, 0.66);
                cr.move_to(cx - ext.width() / 2.0 - ext.x_bearing(), cy - 15.0);
                let _ = cr.show_text(&s.label);
            }

            let pct_txt = format!("{:.0}%", s.pct);
            cr.set_font_size(20.0);
            if let Ok(ext) = cr.text_extents(&pct_txt) {
                cr.set_source_rgba(1.0, 1.0, 1.0, 0.97);
                cr.move_to(cx - ext.width() / 2.0 - ext.x_bearing(), cy + 5.0);
                let _ = cr.show_text(&pct_txt);
            }

            cr.select_font_face("Sans", FontSlant::Normal, FontWeight::Normal);
            cr.set_font_size(10.0);
            if let Ok(ext) = cr.text_extents(&s.value_text) {
                cr.set_source_rgba(0.90, 0.89, 1.0, 0.82);
                cr.move_to(cx - ext.width() / 2.0 - ext.x_bearing(), cy + 21.0);
                let _ = cr.show_text(&s.value_text);
            }
            glib::Propagation::Proceed
        });

        Self {
            widget: area,
            state,
        }
    }

    pub fn set_data(&self, pct: f64, value_text: &str) {
        {
            let mut s = self.state.borrow_mut();
            s.pct = pct.clamp(0.0, 100.0);
            s.value_text = value_text.to_string();
        }
        self.widget.queue_draw();
    }
}

// === RealtimeSparklineChart (Smooth 60s Live Area Curve) ===

struct SparkState {
    max_points: usize,
    primary: VecDeque<f64>,
    secondary: VecDeque<f64>,
    c1: (f64, f64, f64),
    c2: Option<(f64, f64, f64)>,
    show_grid: bool,
}

#[derive(Clone)]
pub struct RealtimeSparklineChart {
    pub widget: gtk::DrawingArea,
    state: Rc<RefCell<SparkState>>,
}

impl RealtimeSparklineChart {
    pub fn new(
        max_points: usize,
        height: i32,
        c1: (f64, f64, f64),
        c2: Option<(f64, f64, f64)>,
        show_grid: bool,
    ) -> Self {
        let area = gtk::DrawingArea::new();
        area.set_size_request(120, height);
        area.set_hexpand(true);

        let mut primary = VecDeque::with_capacity(max_points);
        let mut secondary = VecDeque::with_capacity(max_points);
        for _ in 0..max_points {
            primary.push_back(0.0);
            secondary.push_back(0.0);
        }

        let state = Rc::new(RefCell::new(SparkState {
            max_points,
            primary,
            secondary,
            c1,
            c2,
            show_grid,
        }));

        let st = state.clone();
        area.connect_draw(move |w, cr| {
            let alloc = w.allocation();
            let s = st.borrow();
            draw_sparkline(cr, alloc.width() as f64, alloc.height() as f64, &s);
            glib::Propagation::Proceed
        });

        Self {
            widget: area,
            state,
        }
    }

    pub fn push(&self, p1: f64, p2: Option<f64>) {
        {
            let mut s = self.state.borrow_mut();
            if s.primary.len() >= s.max_points {
                s.primary.pop_front();
            }
            s.primary.push_back(p1.clamp(0.0, 100.0));

            if s.secondary.len() >= s.max_points {
                s.secondary.pop_front();
            }
            s.secondary.push_back(p2.unwrap_or(0.0).clamp(0.0, 100.0));
        }
        self.widget.queue_draw();
    }

    pub fn clear(&self) {
        {
            let mut s = self.state.borrow_mut();
            for v in &mut s.primary {
                *v = 0.0;
            }
            for v in &mut s.secondary {
                *v = 0.0;
            }
        }
        self.widget.queue_draw();
    }

    pub fn peak_primary(&self) -> f64 {
        self.state
            .borrow()
            .primary
            .iter()
            .copied()
            .fold(0.0f64, f64::max)
    }
}

fn draw_sparkline(cr: &Context, width: f64, height: f64, s: &SparkState) {
    let pad_l = 6.0;
    let pad_r = 6.0;
    let pad_t = 8.0;
    let pad_b = 8.0;
    let w = (width - pad_l - pad_r).max(10.0);
    let h = (height - pad_t - pad_b).max(10.0);

    if s.show_grid {
        cr.set_line_width(1.0);
        for frac in [0.25, 0.5, 0.75] {
            let y = pad_t + h * (1.0 - frac);
            cr.set_source_rgba(1.0, 1.0, 1.0, 0.065);
            cr.move_to(pad_l, y);
            cr.line_to(pad_l + w, y);
            let _ = cr.stroke();
        }
        cr.select_font_face("Sans", FontSlant::Normal, FontWeight::Normal);
        cr.set_font_size(9.0);
        cr.set_source_rgba(1.0, 1.0, 1.0, 0.32);
        cr.move_to(pad_l + 2.0, pad_t + 9.0);
        let _ = cr.show_text("100%");
        cr.move_to(pad_l + 2.0, pad_t + h * 0.5 + 3.0);
        let _ = cr.show_text("50%");
    }

    if let Some(c2) = s.c2 {
        if s.secondary.iter().any(|&v| v > 0.2) {
            draw_curve(cr, &s.secondary, pad_l, pad_t, w, h, c2, 0.14, 1.5, true);
        }
    }

    draw_curve(cr, &s.primary, pad_l, pad_t, w, h, s.c1, 0.34, 2.3, false);
}

fn draw_curve(
    cr: &Context,
    vals: &VecDeque<f64>,
    x0: f64,
    y0: f64,
    w: f64,
    h: f64,
    rgb: (f64, f64, f64),
    fill_alpha: f64,
    line_width: f64,
    dashed: bool,
) {
    let n = vals.len();
    if n < 2 {
        return;
    }
    let step = w / (n - 1) as f64;
    let pts: Vec<(f64, f64)> = vals
        .iter()
        .enumerate()
        .map(|(i, &v)| (x0 + i as f64 * step, y0 + h * (1.0 - v / 100.0)))
        .collect();

    // Area fill
    let _ = cr.save();
    cr.move_to(pts[0].0, y0 + h);
    cr.line_to(pts[0].0, pts[0].1);
    for i in 1..n {
        let (px, py) = pts[i - 1];
        let (cx, cy) = pts[i];
        let mx = (px + cx) / 2.0;
        cr.curve_to(mx, py, mx, cy, cx, cy);
    }
    cr.line_to(pts[n - 1].0, y0 + h);
    cr.close_path();

    let grad = LinearGradient::new(0.0, y0, 0.0, y0 + h);
    grad.add_color_stop_rgba(0.0, rgb.0, rgb.1, rgb.2, fill_alpha);
    grad.add_color_stop_rgba(1.0, rgb.0, rgb.1, rgb.2, 0.01);
    let _ = cr.set_source(&grad);
    let _ = cr.fill();
    let _ = cr.restore();

    // Line stroke
    let _ = cr.save();
    cr.set_line_width(line_width);
    cr.set_line_join(LineJoin::Round);
    cr.set_line_cap(LineCap::Round);
    if dashed {
        cr.set_dash(&[4.0, 4.0], 0.0);
    }
    cr.set_source_rgba(rgb.0, rgb.1, rgb.2, if dashed { 0.72 } else { 0.96 });
    cr.move_to(pts[0].0, pts[0].1);
    for i in 1..n {
        let (px, py) = pts[i - 1];
        let (cx, cy) = pts[i];
        let mx = (px + cx) / 2.0;
        cr.curve_to(mx, py, mx, cy, cx, cy);
    }
    let _ = cr.stroke();
    let _ = cr.restore();

    // Glowing live tip dot
    if !dashed {
        let (lx, ly) = pts[n - 1];
        cr.set_source_rgba(rgb.0, rgb.1, rgb.2, 0.36);
        cr.arc(lx, ly, 5.2, 0.0, 2.0 * PI);
        let _ = cr.fill();
        cr.set_source_rgba(1.0, 1.0, 1.0, 0.97);
        cr.arc(lx, ly, 2.3, 0.0, 2.0 * PI);
        let _ = cr.fill();
    }
}
