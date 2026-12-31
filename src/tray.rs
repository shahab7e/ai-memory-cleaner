//! Zorin OS top/bottom panel real-time monitor indicator via libappindicator (Ayatana).

use std::sync::mpsc::Sender;

use gtk::prelude::*;
use libappindicator::{AppIndicator, AppIndicatorStatus};

use crate::monitor::{format_bytes, format_bytes_short, SystemSnapshot};

#[derive(Debug, Clone)]
pub enum TrayCommand {
    ShowFull,
    ShowMini,
    SmartClean,
    DumpModels,
    ClearRamCache,
    CleanDefaultJunk,
    Quit,
}

pub struct PanelTray {
    indicator: AppIndicator,
    _menu: gtk::Menu,
    vram_item: gtk::MenuItem,
    ram_item: gtk::MenuItem,
    ai_item: gtk::MenuItem,
}

impl PanelTray {
    pub fn new(tx: Sender<TrayCommand>) -> Option<Self> {
        let mut indicator = if let Ok(home) = std::env::var("HOME") {
            let icon_dir = format!("{home}/.local/share/icons/hicolor/scalable/apps");
            if std::path::Path::new(&icon_dir).is_dir() {
                AppIndicator::with_path("ai-memory-cleaner", "ai-memory-cleaner", &icon_dir)
            } else {
                AppIndicator::new("ai-memory-cleaner", "ai-memory-cleaner")
            }
        } else {
            AppIndicator::new("ai-memory-cleaner", "ai-memory-cleaner")
        };

        indicator.set_title("AI Memory Cleaner");

        let mut menu = gtk::Menu::new();

        let vram_item = gtk::MenuItem::with_label("VRAM: scanning...");
        vram_item.set_sensitive(false);
        menu.append(&vram_item);

        let ram_item = gtk::MenuItem::with_label("RAM: scanning...");
        ram_item.set_sensitive(false);
        menu.append(&ram_item);

        let ai_item = gtk::MenuItem::with_label("AI Services: checking...");
        ai_item.set_sensitive(false);
        menu.append(&ai_item);

        menu.append(&gtk::SeparatorMenuItem::new());

        let add_action = |m: &gtk::Menu, label: &str, cmd: TrayCommand, sender: &Sender<TrayCommand>| {
            let item = gtk::MenuItem::with_label(label);
            let s = sender.clone();
            item.connect_activate(move |_| {
                let _ = s.send(cmd.clone());
            });
            m.append(&item);
        };

        add_action(&menu, "Smart Clean (Dump Models + RAM Cache)", TrayCommand::SmartClean, &tx);
        add_action(&menu, "Dump AI Models (ComfyUI / Ollama)", TrayCommand::DumpModels, &tx);
        add_action(&menu, "Clear RAM Cache", TrayCommand::ClearRamCache, &tx);
        add_action(&menu, "Clean Safe Caches & Temp Files", TrayCommand::CleanDefaultJunk, &tx);

        menu.append(&gtk::SeparatorMenuItem::new());

        add_action(&menu, "Open AI Memory Cleaner", TrayCommand::ShowFull, &tx);
        add_action(&menu, "Open Mini Monitor", TrayCommand::ShowMini, &tx);

        menu.append(&gtk::SeparatorMenuItem::new());

        add_action(&menu, "Quit", TrayCommand::Quit, &tx);

        menu.show_all();
        // Attach menu before activating status & label
        indicator.set_menu(&mut menu);
        indicator.set_status(AppIndicatorStatus::Active);
        indicator.set_label(" VRAM -- · RAM --", "VRAM 99.9G · RAM 99.9G");

        Some(Self {
            indicator,
            _menu: menu,
            vram_item,
            ram_item,
            ai_item,
        })
    }

    pub fn update(&mut self, snap: &SystemSnapshot) {
        let panel_text = if snap.gpu.available {
            format!(
                " VRAM {} · RAM {}",
                format_bytes_short(snap.gpu.vram_used),
                format_bytes_short(snap.ram.used)
            )
        } else {
            format!(" RAM {} ({:.0}%)", format_bytes_short(snap.ram.used), snap.ram.used_percent())
        };
        self.indicator.set_label(&panel_text, "VRAM 99.9G · RAM 99.9G");

        if snap.gpu.available {
            let mut gpu_line = format!(
                "VRAM: {} / {} ({:.0}%)",
                format_bytes(snap.gpu.vram_used),
                format_bytes(snap.gpu.vram_total),
                snap.gpu.vram_percent()
            );
            if let Some(load) = snap.gpu.busy_percent {
                gpu_line.push_str(&format!(" · GPU {load}%"));
            }
            if let Some(temp) = snap.gpu.temp_c {
                gpu_line.push_str(&format!(" · {temp}°C"));
            }
            self.vram_item.set_label(&gpu_line);
        } else {
            self.vram_item.set_label("GPU: No dedicated VRAM detected");
        }

        self.ram_item.set_label(&format!(
            "RAM: {} / {} ({:.0}%) · Cache {}",
            format_bytes(snap.ram.used),
            format_bytes(snap.ram.total),
            snap.ram.used_percent(),
            format_bytes(snap.ram.reclaimable_cache())
        ));

        if !snap.services.is_empty() {
            let active: Vec<String> = snap
                .services
                .iter()
                .filter(|s| s.running)
                .map(|s| {
                    if !s.loaded_models.is_empty() {
                        format!("{} ({})", s.name, s.loaded_models.len())
                    } else if s.busy {
                        format!("{} (Busy)", s.name)
                    } else {
                        s.name.clone()
                    }
                })
                .collect();
            if active.is_empty() {
                self.ai_item.set_label("AI Services: None running");
            } else {
                self.ai_item.set_label(&format!("AI Active: {}", active.join(", ")));
            }
        }
    }
}
