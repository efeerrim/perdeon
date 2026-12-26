//! Platform Capabilities & OS Permissions inspection tab.

use eframe::egui::{self, RichText};

use crate::core::capabilities::{CapabilityEntry, PlatformCapabilities};
use crate::gui::i18n::Lang;
use crate::gui::theme::Palette;
use crate::gui::widgets::{capability_badge, card, section_header, status_chip};

pub fn render_capabilities_tab(
    ui: &mut egui::Ui,
    p: Palette,
    lang: Lang,
    caps: &PlatformCapabilities,
    on_refresh: &mut bool,
) {
    section_header(
        ui,
        p,
        lang.t(
            "Sistem desteği",
            "System support",
        ),
        lang.t(
            "Perdeon'un hangi özelliğinin bu bilgisayarda çalıştığı. Bilgiler sistemin kendisinden okunur.",
            "Which features of Perdeon work on this computer, as read from the system itself.",
        ),
    );

    card(ui, p, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(lang.t("Aktif Oturum Ortamı", "Active Environment"))
                    .strong()
                    .size(14.0),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(lang.t("Yenile", "Refresh")).clicked() {
                    *on_refresh = true;
                }
            });
        });
        ui.add_space(6.0);
        ui.label(format!(
            "{}: {} ({})  |  {}: {}  |  {}: {}",
            lang.t("İşletim sistemi", "OS"),
            caps.os,
            caps.arch,
            lang.t("Görüntü sunucusu", "Display server"),
            caps.display_server.as_str(),
            lang.t("Masaüstü", "Desktop"),
            caps.desktop_environment
        ));
        if caps.is_xwayland {
            ui.label(
                RichText::new(lang.t(
                    "XWayland algılandı; ancak Perdeon XWayland'ı yerel Wayland desteği gibi raporlamaz.",
                    "XWayland detected; Perdeon reports native Wayland capabilities honestly without faking parity via XWayland.",
                ))
                .color(p.text_secondary)
                .size(12.0),
            );
        }
    });

    ui.add_space(14.0);

    card(ui, p, |ui| {
        ui.label(
            RichText::new(lang.t("Özellik Destek Matrisi", "Feature Support Matrix"))
                .strong()
                .size(14.0),
        );
        ui.add_space(8.0);

        let rows: [(&str, &CapabilityEntry); 15] = [
            (
                lang.t("Monitör keşfi", "Monitor discovery"),
                &caps.monitor_discovery,
            ),
            (
                lang.t("Monitör kimliği ve topoloji", "Monitor topology & IDs"),
                &caps.monitor_topology_and_id,
            ),
            (
                lang.t("Ekran düzeni değişimi", "Display layout switching"),
                &caps.layout_change,
            ),
            (
                lang.t("Dinamik aynalama", "Dynamic mirroring"),
                &caps.mirroring,
            ),
            (
                lang.t("Poster perde yüzeyi", "Poster curtain surface"),
                &caps.poster_surface,
            ),
            (
                lang.t("Pencere katmanı kontrolü", "Window layer control"),
                &caps.window_layer_control,
            ),
            (
                lang.t("İmleç kısıtlama", "Pointer confinement"),
                &caps.pointer_confinement,
            ),
            (
                lang.t("Süreç keşfi", "Process discovery"),
                &caps.process_discovery,
            ),
            (
                lang.t("Oturum olayları", "Session events"),
                &caps.session_events,
            ),
            (
                lang.t("Uyku ve uyanma olayları", "Sleep & wake events"),
                &caps.sleep_wake_events,
            ),
            (
                lang.t("Ekran kilidi olayları", "Screen lock events"),
                &caps.screen_lock_events,
            ),
            (
                lang.t("Monitör tak-çıkar olayları", "Monitor hotplug events"),
                &caps.hotplug_events,
            ),
            (
                lang.t("Durum snapshot ve kurtarma", "State snapshot & recovery"),
                &caps.snapshot_recovery,
            ),
            (
                lang.t("Oturum açılışında başlatma", "Login autostart"),
                &caps.autostart,
            ),
            (
                lang.t("Sistem tepsisi / menü çubuğu", "System tray / menu bar"),
                &caps.system_tray,
            ),
        ];

        for (label, entry) in rows {
            ui.horizontal_wrapped(|ui| {
                capability_badge(ui, entry.state, p, lang);
                ui.label(RichText::new(label).strong().size(13.0));
                if !entry.mechanism.is_empty() {
                    ui.label(
                        RichText::new(format!("[{}]", entry.mechanism))
                            .monospace()
                            .size(11.5)
                            .color(p.text_secondary),
                    );
                }
            });
            if !entry.detail.is_empty() {
                ui.label(
                    RichText::new(format!("    {}", entry.detail))
                        .size(12.0)
                        .color(p.text_secondary),
                );
            }
            if let Some(hint) = &entry.action_hint {
                ui.label(
                    RichText::new(format!("    -> {hint}"))
                        .size(11.5)
                        .color(p.status_warn),
                );
            }
            ui.add_space(4.0);
        }
    });

    if !caps.permissions.is_empty() {
        ui.add_space(14.0);
        card(ui, p, |ui| {
            ui.label(
                RichText::new(lang.t("İşletim Sistemi İzinleri", "Operating System Permissions"))
                    .strong()
                    .size(14.0),
            );
            ui.add_space(8.0);
            for perm in &caps.permissions {
                ui.horizontal_wrapped(|ui| {
                    status_chip(
                        ui,
                        if perm.granted {
                            p.status_ok
                        } else {
                            p.status_warn
                        },
                        p,
                        if perm.granted {
                            lang.t("Verildi", "Granted")
                        } else {
                            lang.t("Gerekli", "Required")
                        },
                    );
                    ui.label(RichText::new(&perm.name).strong().monospace());
                    if !perm.required_for.is_empty() {
                        ui.label(
                            RichText::new(format!("({})", perm.required_for.join(", ")))
                                .size(12.0)
                                .color(p.text_secondary),
                        );
                    }
                });
                ui.label(
                    RichText::new(format!("    {}", perm.instructions))
                        .size(12.0)
                        .color(p.text_secondary),
                );
                ui.add_space(4.0);
            }
        });
    }
}
