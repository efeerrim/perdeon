//! The technical pages about screens and automation, for people who want every option.

use eframe::egui::{self, Align, Frame, Layout, Margin, RichText, Rounding, Stroke};

use crate::config::{
    parse_restore_mode, AutomationPolicy, Placement, PointerGuard, PointerPolicy,
    PosterOutputsSpec, ProtectionMode, RestoreMode, WindowMode,
};
use crate::core::capabilities::DisplayServerKind;
use crate::gui::app::SettingsApp;
use crate::gui::theme::Palette;
use crate::gui::widgets::{card, note, scroll_page, section_header, seg_button, text_field};
use crate::platform::list_running_processes_platform;

const PRESET_PROCESSES: &[(&str, &str)] = &[
    ("xfreerdp3", "FreeRDP 3"),
    ("xfreerdp", "FreeRDP 2"),
    ("remmina", "Remmina"),
    ("wlfreerdp", "wlFreeRDP"),
    ("rustdesk", "RustDesk"),
    ("vncviewer", "VNC Viewer"),
    ("anydesk", "AnyDesk"),
    ("obs", "OBS Studio"),
    ("vlc", "VLC"),
    ("mpv", "mpv"),
];

impl SettingsApp {
    pub(super) fn render_displays_tab(&mut self, ui: &mut egui::Ui, p: Palette) {
        let lang = self.lang;
        section_header(
            ui,
            p,
            lang.t("Ekranlar ve imleç", "Screens and pointer"),
            lang.t(
                "Hangi ekranın ne için kullanılacağı, imlecin nerede kalacağı ve uykudan uyanınca ne olacağı.",
                "Configure primary and poster outputs, pointer confinement, and suspend/resume behavior.",
            ),
        );

        // Bağlı monitör özeti
        let is_x11 = self.capabilities.display_server == DisplayServerKind::LinuxX11;
        card(ui, p, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(if is_x11 {
                        lang.t("Algılanan Monitörler (RandR)", "Detected Monitors (RandR)")
                    } else {
                        lang.t("Algılanan Monitörler", "Detected Monitors")
                    })
                    .strong()
                    .size(14.0),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button(lang.t("Yenile", "Refresh")).clicked() {
                        self.refresh_monitors();
                    }
                });
            });
            ui.add_space(6.0);

            if let Some(err) = &self.topology_error {
                ui.label(RichText::new(err).color(p.status_err));
            } else if let Some(topo) = &self.topology {
                let connected: Vec<_> = topo.outputs.iter().filter(|o| o.connected).collect();
                if connected.is_empty() {
                    ui.label(
                        RichText::new(lang.t(
                            "Bağlı monitör algılanamadı.",
                            "No connected monitors detected.",
                        ))
                        .color(p.text_secondary),
                    );
                } else {
                    for out in connected {
                        let mode_str = out
                            .current_mode
                            .as_ref()
                            .map(ToString::to_string)
                            .unwrap_or_else(|| lang.t("kapalı", "off").to_string());
                        let geom_str = out
                            .geometry
                            .map(|g| g.to_string())
                            .unwrap_or_else(|| "-".to_string());
                        let role_tag = if out.is_primary {
                            lang.t("Birincil", "Primary")
                        } else {
                            lang.t("İkincil", "Secondary")
                        };
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&out.name).strong());
                            ui.label(
                                RichText::new(format!("[{role_tag}] {mode_str}  ({geom_str})"))
                                    .color(p.text_secondary),
                            );
                        });
                    }
                }
            }
        });

        ui.add_space(14.0);

        // Monitör Rolleri
        card(ui, p, |ui| {
            ui.label(
                RichText::new(lang.t("Ekran Rolleri", "Display Roles"))
                    .strong()
                    .size(14.0),
            );
            ui.add_space(8.0);

            let connected_names: Vec<String> = self
                .topology
                .as_ref()
                .map(|t| {
                    t.outputs
                        .iter()
                        .filter(|o| o.connected)
                        .map(|o| o.name.clone())
                        .collect()
                })
                .unwrap_or_default();

            // Birincil ekran seçimi
            ui.horizontal(|ui| {
                ui.label(lang.t("Birincil ekran:", "Primary display:"));
                egui::ComboBox::from_id_salt("primary_combo")
                    .selected_text(if self.config.general.primary == "auto" {
                        lang.t("Otomatik (auto)", "Automatic (auto)").to_string()
                    } else {
                        self.config.general.primary.clone()
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut self.config.general.primary,
                            "auto".to_string(),
                            lang.t("Otomatik (auto)", "Automatic (auto)"),
                        );
                        for name in &connected_names {
                            ui.selectable_value(
                                &mut self.config.general.primary,
                                name.clone(),
                                name,
                            );
                        }
                    });
            });

            ui.add_space(8.0);

            // Poster ekranları seçimi
            let mut is_auto_posters =
                matches!(self.config.general.poster_outputs, PosterOutputsSpec::Auto);
            ui.horizontal(|ui| {
                ui.label(lang.t("Poster ekranları:", "Poster displays:"));
                if seg_button(
                    ui,
                    lang.t("Otomatik (tüm ikinciller)", "Auto (all secondary)"),
                    is_auto_posters,
                    p,
                )
                .clicked()
                {
                    self.config.general.poster_outputs = PosterOutputsSpec::Auto;
                    is_auto_posters = true;
                }
                if seg_button(
                    ui,
                    lang.t("Belirli çıktılar", "Specific outputs"),
                    !is_auto_posters,
                    p,
                )
                .clicked()
                    && is_auto_posters
                {
                    let defaults: Vec<String> = connected_names
                        .iter()
                        .filter(|n| **n != self.config.general.primary)
                        .cloned()
                        .collect();
                    let list = if defaults.is_empty() {
                        vec!["HDMI-1".to_string()]
                    } else {
                        defaults
                    };
                    self.config.general.poster_outputs = PosterOutputsSpec::Outputs(list);
                }
            });

            if let PosterOutputsSpec::Outputs(list) = &mut self.config.general.poster_outputs {
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    for name in &connected_names {
                        if *name == self.config.general.primary {
                            continue;
                        }
                        let mut checked = list.contains(name);
                        if ui.checkbox(&mut checked, name).changed() {
                            if checked && !list.contains(name) {
                                list.push(name.clone());
                            } else if !checked && list.len() > 1 {
                                list.retain(|n| n != name);
                            }
                        }
                    }
                });
                ui.horizontal(|ui| {
                    ui.add(
                        text_field(&mut self.custom_poster_output)
                            .desired_width(150.0)
                            .hint_text("HDMI-2 / DP-1"),
                    );
                    if ui.button(lang.t("Çıktı Ekle", "Add Output")).clicked() {
                        let clean = self.custom_poster_output.trim().to_string();
                        if !clean.is_empty() && !list.contains(&clean) {
                            list.push(clean);
                            self.custom_poster_output.clear();
                        }
                    }
                });
            }
        });

        ui.add_space(14.0);

        // Fare Hapsi ve Uyku / Uyanma Davranışı
        card(ui, p, |ui| {
            ui.label(
                RichText::new(lang.t("Koruma ve Uyku Davranışı", "Confinement & Sleep Behavior"))
                    .strong()
                    .size(14.0),
            );
            ui.add_space(8.0);

            let mut confined = self.config.general.pointer_jail;
            if ui
                .checkbox(
                    &mut confined,
                    lang.t(
                        "Poster modunda imleç kısıtlamasını etkinleştir",
                        "Enable pointer confinement in poster mode",
                    ),
                )
                .changed()
            {
                self.config.general.switch_pointer_jail(confined);
            }
            ui.horizontal_wrapped(|ui| {
                ui.label(lang.t("İmleç kısıtlama politikası:", "Pointer policy:"));
                for (pol, lbl) in [
                    (
                        PointerPolicy::BlockPosterOutputs,
                        lang.t("Poster ekranlarını engelle", "Block poster outputs"),
                    ),
                    (
                        PointerPolicy::PrimaryOnly,
                        lang.t("Yalnız birincil ekran", "Primary only"),
                    ),
                    (PointerPolicy::Disabled, lang.t("Kapalı", "Disabled")),
                ] {
                    let active = self.config.general.effective_pointer_policy() == pol;
                    if seg_button(ui, lbl, active, p).clicked() {
                        self.config.general.pointer_policy = pol;
                        self.config.general.pointer_jail = pol != PointerPolicy::Disabled;
                    }
                }
            });
            if self.permissions.accessibility.is_some() && self.config.general.pointer_jail {
                self.pointer_guard_choice(ui);
            }
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(lang.t("Perde koruma modu:", "Curtain protection mode:"));
                if seg_button(
                    ui,
                    lang.t("Standart (duvar kağıdı)", "Standard (wallpaper)"),
                    self.config.poster.protection_mode == ProtectionMode::Standard,
                    p,
                )
                .clicked()
                {
                    self.config.poster.protection_mode = ProtectionMode::Standard;
                }
                if seg_button(
                    ui,
                    lang.t("Sıkı (pencerelerin üstünde)", "Strict (above windows)"),
                    self.config.poster.protection_mode == ProtectionMode::Strict,
                    p,
                )
                .clicked()
                {
                    self.config.poster.protection_mode = ProtectionMode::Strict;
                }
            });
            note(
                ui,
                p,
                lang.t(
                    "Sıkı modda bile sistem uyarıları görünebilir. Poster ekranı kilitlemez.",
                    "System alerts may appear even in strict mode. The poster does not lock the screen.",
                ),
            );
            if self.config.poster.protection_mode == ProtectionMode::Strict {
                let mut evac = self.config.poster.evacuate_windows.unwrap_or(true);
                if ui
                    .checkbox(
                        &mut evac,
                        lang.t(
                            "İkincil ekrana sızan pencereleri birincil ekrana geri taşı",
                            "Evacuate stray windows from poster screens back to primary",
                        ),
                    )
                    .changed()
                {
                    self.config.poster.evacuate_windows = Some(evac);
                }
            }
            ui.add_space(4.0);
            ui.checkbox(
                &mut self.config.general.poster_on_sleep,
                lang.t(
                    "Bilgisayar uyku moduna geçerken ve uyanınca poster modunda kal",
                    "Switch to and keep poster mode across system suspend and resume",
                ),
            );
            ui.label(
                RichText::new(if cfg!(target_os = "linux") {
                    lang.t(
                        "Destekleyen Linux sistemlerde systemd-logind gecikme kilidiyle uykudan hemen önce ekranı postere alır, uyanışta çözünürlüğü ve imleç sınırını yeniler.",
                        "On Linux with systemd-logind, switches to poster mode right before suspend and re-arms resolution and pointer barriers on wake.",
                    )
                } else {
                    lang.t(
                        "İşletim sistemi uyku/uyanma olaylarını desteklediğinde uykudan önce poster moduna döner (ayrıntılar için Yetenekler sekmesine bakın).",
                        "Switches to poster mode on suspend/resume where supported by the OS (see Capabilities tab for host details).",
                    )
                })
                .color(p.text_secondary)
                .size(12.0),
            );
            if is_x11 {
                ui.add_space(6.0);
                ui.checkbox(
                    &mut self.config.general.listen_randr,
                    lang.t(
                        "Monitör tak-çıkar (hotplug) olaylarını canlı dinle (RandR)",
                        "Listen to live monitor hotplug events (RandR)",
                    ),
                );
            }
        });

        ui.add_space(14.0);

        // Ayna Dönüşü, Yerleşim ve Pencere Katmanı
        card(ui, p, |ui| {
            ui.label(
                RichText::new(lang.t("Geri Yükleme ve Pencere Katmanı", "Restore & Window Layer"))
                    .strong()
                    .size(14.0),
            );
            ui.add_space(8.0);

            ui.horizontal(|ui| {
                ui.label(lang.t("Dönüş çözünürlüğü:", "Restore resolution:"));
                let is_snap = matches!(self.config.mirror.restore_mode, RestoreMode::Snapshot);
                let is_max = matches!(self.config.mirror.restore_mode, RestoreMode::Max);
                let is_exp = matches!(
                    self.config.mirror.restore_mode,
                    RestoreMode::Explicit { .. }
                );

                if seg_button(
                    ui,
                    lang.t("Snapshot (önerilen)", "Snapshot (recommended)"),
                    is_snap,
                    p,
                )
                .clicked()
                {
                    self.config.mirror.restore_mode = RestoreMode::Snapshot;
                }
                if seg_button(ui, lang.t("En Yüksek (max)", "Maximum (max)"), is_max, p).clicked()
                {
                    self.config.mirror.restore_mode = RestoreMode::Max;
                }
                if seg_button(ui, lang.t("Sabit (GxY@Hz)", "Custom (WxH@Hz)"), is_exp, p).clicked()
                {
                    if let Ok(parsed) = parse_restore_mode(&self.restore_custom_input) {
                        self.config.mirror.restore_mode = parsed;
                    }
                }
            });

            if matches!(
                self.config.mirror.restore_mode,
                RestoreMode::Explicit { .. }
            ) {
                ui.horizontal(|ui| {
                    ui.label(lang.t("Çözünürlük:", "Mode:"));
                    let ed = ui.add(
                        text_field(&mut self.restore_custom_input)
                            .desired_width(150.0)
                            .hint_text("3840x2160@30"),
                    );
                    if ed.changed() {
                        if let Ok(parsed) = parse_restore_mode(&self.restore_custom_input) {
                            self.config.mirror.restore_mode = parsed;
                        }
                    }
                });
            }

            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(lang.t("En yüksek tazeleme sınırı (Hz):", "Max refresh cap (Hz):"));
                let mut hz = self.config.mirror.max_refresh as f32;
                if ui
                    .add(
                        egui::DragValue::new(&mut hz)
                            .range(24.0..=240.0)
                            .speed(1.0)
                            .suffix(" Hz"),
                    )
                    .changed()
                {
                    self.config.mirror.max_refresh = f64::from(hz);
                }

                ui.add_space(16.0);
                ui.label(lang.t("Yerleşim:", "Placement:"));
                let places = [
                    (Placement::RightOfPrimary, lang.t("Sağda", "Right")),
                    (Placement::LeftOfPrimary, lang.t("Solda", "Left")),
                    (Placement::AbovePrimary, lang.t("Üstte", "Above")),
                    (Placement::BelowPrimary, lang.t("Altta", "Below")),
                ];
                let cur_label = places
                    .iter()
                    .find(|(pl, _)| *pl == self.config.mirror.placement)
                    .map(|(_, l)| *l)
                    .unwrap_or("Right");
                egui::ComboBox::from_id_salt("placement_combo")
                    .selected_text(cur_label)
                    .show_ui(ui, |ui| {
                        for (pl, lbl) in places {
                            ui.selectable_value(&mut self.config.mirror.placement, pl, lbl);
                        }
                    });
            });

            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(lang.t("Pencere katmanı:", "Window layer:"));
                let layers = [
                    (WindowMode::EwmhBelow, "ewmh-below"),
                    (WindowMode::StrictAbove, "strict-above"),
                    (WindowMode::Desktop, "desktop"),
                    (WindowMode::Override, "override"),
                ];
                for (wm, lbl) in layers {
                    if seg_button(ui, lbl, self.config.poster.window_mode == wm, p).clicked() {
                        self.config.poster.window_mode = wm;
                    }
                }
            });
        });
    }

    /// How firmly macOS holds the pointer. The other systems have only one way.
    fn pointer_guard_choice(&mut self, ui: &mut egui::Ui) {
        let (p, lang) = (self.palette, self.lang);
        let strict =
            self.config.general.pointer_guard == PointerGuard::Strict || self.pointer_is_held();
        ui.horizontal_wrapped(|ui| {
            ui.label(lang.t("İmleç koruma yöntemi:", "Pointer guard:"));
            for (guard, label) in [
                (
                    PointerGuard::Standard,
                    lang.t("Standart (izin gerekmez)", "Standard (no permission)"),
                ),
                (
                    PointerGuard::Strict,
                    lang.t(
                        "Sıkı (macOS izni gerekir)",
                        "Strict (needs a macOS permission)",
                    ),
                ),
            ] {
                let active = strict == (guard == PointerGuard::Strict);
                if seg_button(ui, label, active, p).clicked() {
                    self.config.general.pointer_guard = guard;
                }
            }
        });
        let ctx = ui.ctx().clone();
        self.strict_pointer_permission(ui, &ctx);
    }

    pub(super) fn render_triggers_tab(&mut self, ui: &mut egui::Ui, p: Palette) {
        let lang = self.lang;
        section_header(
            ui,
            p,
            lang.t("Otomasyon kuralları", "Automation rules"),
            lang.t(
                "Bu listedeki bir program başladığında ekranınız paylaşılır, kapandıktan sonra gecikme süresi dolunca poster geri gelir.",
                "Your screen is shared when a listed program starts. The poster returns after the program has ended and the delay has passed.",
            ),
        );

        // Otomasyon politikası ve kullanıcı güvenliği
        card(ui, p, |ui| {
            ui.label(
                RichText::new(lang.t("Otomasyon Politikası", "Automation Policy"))
                    .strong()
                    .size(14.0),
            );
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                for (pol, lbl) in [
                    (
                        AutomationPolicy::Auto,
                        lang.t("Otomatik aynala", "Auto mirror"),
                    ),
                    (
                        AutomationPolicy::Confirm,
                        lang.t("Onay bekle", "Require confirmation"),
                    ),
                    (AutomationPolicy::Disabled, lang.t("Devre dışı", "Disabled")),
                ] {
                    if seg_button(ui, lbl, self.config.triggers.policy == pol, p).clicked() {
                        self.config.triggers.policy = pol;
                    }
                }
            });
            ui.add_space(4.0);
            ui.checkbox(
                &mut self.config.triggers.match_current_user_only,
                lang.t(
                    "Yalnızca kendi kullanıcı oturumumdaki süreçleri eşleştir (çok kullanıcılı güvenlik)",
                    "Match processes belonging to my user session only (multi-user safety)",
                ),
            );
        });
        ui.add_space(14.0);

        // Aktif süreç listesi + manuel ekleme
        card(ui, p, |ui| {
            ui.label(
                RichText::new(lang.t("İzlenen Süreçler", "Watched Processes"))
                    .strong()
                    .size(14.0),
            );
            ui.add_space(8.0);

            if self.config.triggers.processes.is_empty() {
                ui.label(
                    RichText::new(lang.t(
                        "Henüz tetikleyici eklenmedi. Aşağıdan uygulama seçin veya süreç adı yazın.",
                        "No triggers configured yet. Pick a preset below or enter a process name.",
                    ))
                    .color(p.text_secondary),
                );
            } else {
                let mut remove_idx = None;
                ui.horizontal_wrapped(|ui| {
                    for (idx, proc_name) in self.config.triggers.processes.iter().enumerate() {
                        Frame::none()
                            .fill(p.surface_subtle)
                            .stroke(Stroke::new(1.0_f32, p.border))
                            .rounding(Rounding::same(6.0))
                            .inner_margin(Margin::symmetric(10.0, 5.0))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(proc_name).strong());
                                    if ui
                                        .small_button("×")
                                        .on_hover_text(lang.t("Kaldır", "Remove"))
                                        .clicked()
                                    {
                                        remove_idx = Some(idx);
                                    }
                                });
                            });
                    }
                });
                if let Some(idx) = remove_idx {
                    self.config.triggers.processes.remove(idx);
                }
            }

            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let input = ui.add(
                    text_field(&mut self.new_process_input)
                        .desired_width(240.0)
                        .hint_text(lang.t(
                            "Süreç adı (örn. xfreerdp3, obs, vlc)",
                            "Process name (e.g. xfreerdp3, obs, vlc)",
                        )),
                );
                let enter_pressed =
                    input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if ui.button(lang.t("Ekle", "Add")).clicked() || enter_pressed {
                    let trimmed = self.new_process_input.trim().to_string();
                    if !trimmed.is_empty() && !self.config.triggers.processes.contains(&trimmed) {
                        self.config.triggers.processes.push(trimmed);
                        self.new_process_input.clear();
                    }
                }
            });

            ui.add_space(12.0);
            ui.label(
                RichText::new(lang.t(
                    "Yaygın Uygulamalar (tek tıkla ekle)",
                    "Common Presets (one click)",
                ))
                .color(p.text_secondary)
                .size(12.5),
            );
            ui.horizontal_wrapped(|ui| {
                for (proc_id, title) in PRESET_PROCESSES {
                    if self.config.triggers.processes.iter().any(|s| s == proc_id) {
                        continue;
                    }
                    if ui.button(format!("+ {title} ({proc_id})")).clicked() {
                        self.config.triggers.processes.push((*proc_id).to_string());
                    }
                }
            });
        });

        ui.add_space(14.0);

        // Çalışan süreçlerden seçme aracı
        card(ui, p, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(
                        lang.t("Çalışan Uygulamalardan Seç", "Pick from Running Processes"),
                    )
                    .strong()
                    .size(14.0),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let toggle_lbl = if self.show_running_picker {
                        lang.t("Yenile", "Refresh")
                    } else {
                        lang.t("Listeyi Göster", "Show Running")
                    };
                    if ui.button(toggle_lbl).clicked() {
                        self.running_procs = list_running_processes_platform();
                        self.show_running_picker = true;
                    }
                });
            });

            if self.show_running_picker {
                ui.add_space(6.0);
                ui.add(
                    text_field(&mut self.running_procs_filter)
                        .desired_width(260.0)
                        .hint_text(lang.t("Süreç ara…", "Filter processes…")),
                );
                ui.add_space(6.0);
                let needle = self.running_procs_filter.trim().to_ascii_lowercase();
                let filtered: Vec<String> = self
                    .running_procs
                    .iter()
                    .filter(|n| needle.is_empty() || n.to_ascii_lowercase().contains(&needle))
                    .filter(|n| !self.config.triggers.processes.contains(n))
                    .cloned()
                    .collect();

                if filtered.is_empty() {
                    ui.label(
                        RichText::new(lang.t(
                            "Eşleşen yeni süreç bulunamadı.",
                            "No matching processes found.",
                        ))
                        .color(p.text_secondary),
                    );
                } else {
                    scroll_page(ui)
                        .id_salt("running_procs_scroll")
                        .max_height(150.0)
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                for name in filtered {
                                    if ui.button(format!("+ {name}")).clicked() {
                                        self.config.triggers.processes.push(name);
                                    }
                                }
                            });
                        });
                }
            }
        });

        ui.add_space(14.0);

        // Zamanlama ayarları
        card(ui, p, |ui| {
            ui.label(
                RichText::new(lang.t("Zamanlama", "Timing"))
                    .strong()
                    .size(14.0),
            );
            ui.add_space(8.0);

            ui.horizontal(|ui| {
                ui.label(lang.t(
                    "Postere dönüş gecikmesi (grace_ms):",
                    "Return-to-poster delay (grace_ms):",
                ));
                let mut grace = self.config.mirror.grace_ms;
                if ui
                    .add(egui::Slider::new(&mut grace, 0..=10_000).suffix(" ms"))
                    .changed()
                {
                    self.config.mirror.grace_ms = grace;
                }
            });

            ui.horizontal(|ui| {
                ui.label(lang.t(
                    "Harici oturum zaman aşımı (dakika, 0 = kapalı):",
                    "External session timeout (minutes, 0 = disabled):",
                ));
                let mut mins = self.config.triggers.session_timeout_min;
                if ui
                    .add(
                        egui::DragValue::new(&mut mins)
                            .range(0..=480)
                            .suffix(lang.t(" dk", " min")),
                    )
                    .changed()
                {
                    self.config.triggers.session_timeout_min = mins;
                }
            });
        });
    }
}
