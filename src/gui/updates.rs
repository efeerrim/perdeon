//! Two independent choices shared by setup, first launch after an upgrade and Settings.
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use eframe::egui::{self, RichText};

use super::app::{BgEvent, Page, SettingsApp};
use super::i18n::Lang;
use super::widgets::{
    card, heading, note, open_folder_in_file_manager, plain_button, primary_button, separator,
    switch_row,
};
use crate::core::types::EffectiveMode;
use crate::updates::{Action, Channel, Failure, Preferences, Status, Store};

pub(super) struct Updates {
    store: Store,
    chosen: Option<Preferences>,
    editing: Preferences,
    status: Status,
    stamp: Option<SystemTime>,
    next_poll: Instant,
    next_auto: Instant,
    working: bool,
    dismissed: Option<(String, bool)>,
}

impl Updates {
    pub fn new() -> Self {
        let store = Store::local();
        let chosen = store.preferences();
        let mut editing = chosen.unwrap_or_default();
        editing.auto_download &= store.channel.direct();
        Self {
            stamp: store.changed_at(),
            status: store.status(),
            store,
            chosen,
            editing,
            next_poll: Instant::now(),
            next_auto: Instant::now(),
            working: false,
            dismissed: None,
        }
    }
}

impl SettingsApp {
    pub(super) fn poll_updates(&mut self, ctx: &egui::Context) {
        let u = &mut self.updates;
        if u.next_poll > Instant::now() {
            return;
        }
        u.next_poll = Instant::now() + Duration::from_secs(2);
        let stamp = u.store.changed_at();
        if u.stamp != stamp {
            u.stamp = stamp;
            u.status = u.store.status();
        }
        if !u.working && u.chosen.is_some_and(|p| p.auto_check) && Instant::now() >= u.next_auto {
            u.next_auto = Instant::now() + Duration::from_secs(15 * 60);
            self.start_check(ctx, Action::Automatic);
        }
    }

    fn start_check(&mut self, ctx: &egui::Context, action: Action) {
        if self.updates.working {
            return;
        }
        self.updates.working = true;
        let store = self.updates.store.clone();
        self.in_background(ctx, move || {
            BgEvent::ReleaseCheck(Box::new(store.run(action)))
        });
    }

    pub(super) fn update_finished(&mut self, result: Result<Status, Failure>) {
        self.updates.working = false;
        match result {
            Ok(status) => self.updates.status = status,
            Err(error) => self.updates.status.failure = Some(error),
        }
    }

    pub(super) fn reveal_update(&mut self, result: Result<PathBuf, Failure>) {
        self.updates.working = false;
        match result {
            Ok(dir) => open_folder_in_file_manager(&dir),
            Err(error) => {
                self.updates.status = self.updates.store.status();
                self.updates.status.failure = Some(error);
            }
        }
    }

    pub(super) fn update_choices(&mut self, ui: &mut egui::Ui, ask: bool) {
        let (p, l) = (self.palette, self.lang);
        let channel = self.updates.store.channel;
        let prefs = &mut self.updates.editing;
        let check = if ask {
            l.t(
                "Yeni sürümler otomatik kontrol edilsin mi?",
                "Check for updates automatically?",
            )
        } else {
            l.t(
                "Güncellemeleri otomatik kontrol et",
                "Check for updates automatically",
            )
        };
        if switch_row(
            ui,
            p,
            prefs.auto_check,
            true,
            check,
            l.t(
                "Açarsanız Perdeon günde bir kez GitHub'da yeni sürüm arar.",
                "If enabled, Perdeon checks GitHub once a day.",
            ),
        ) {
            prefs.auto_check = !prefs.auto_check;
        }
        separator(ui, p);
        let download = if ask {
            l.t(
                "Yeni sürüm bulununca indirilsin mi?",
                "Download new versions automatically?",
            )
        } else {
            l.t(
                "Güncellemeleri otomatik indir",
                "Download updates automatically",
            )
        };
        let hint = match channel {
            Channel::Managed => l.t(
                "Bu kurulumu paket yöneticiniz günceller. Perdeon yalnızca yeni sürümü bildirir.",
                "Your package manager handles updates. Perdeon will only notify you.",
            ),
            Channel::Unsupported => l.t(
                "Bu platform için indirilebilir paket yok.",
                "There is no downloadable package for this platform.",
            ),
            _ if prefs.auto_check => l.t(
                "Dosya arka planda indirilir. Kurulumu siz başlatırsınız.",
                "The file downloads in the background. You start the installation.",
            ),
            _ => l.t(
                "Açarsanız siz kontrol ettiğinizde indirme başlar. Kurulum zamanını siz seçersiniz.",
                "If enabled, a manual check also downloads the file. You choose when to install.",
            ),
        };
        if switch_row(ui, p, prefs.auto_download, channel.direct(), download, hint) {
            prefs.auto_download = !prefs.auto_download;
        }
    }

    pub(super) fn save_update_choices(&mut self, ctx: &egui::Context) {
        let u = &mut self.updates;
        if let Err(error) = u.store.choose(u.editing) {
            u.editing = u.chosen.unwrap_or_default();
            self.tell_error(failure(self.lang, error), None);
            return;
        }
        let enabled = u.editing.auto_check && !u.chosen.is_some_and(|p| p.auto_check);
        u.chosen = Some(u.editing);
        if enabled {
            u.next_auto = Instant::now() + Duration::from_secs(15 * 60);
            self.start_check(ctx, Action::Automatic);
        }
    }

    fn sharing(&self) -> bool {
        self.daemon_status
            .as_ref()
            .is_some_and(|s| s.mode == EffectiveMode::Mirror || s.external_session)
    }

    pub(super) fn initial_update_choices(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        // Also covers existing installations and users who skip the screen wizard.
        if self.updates.chosen.is_some() || self.sharing() {
            return;
        }
        let (p, l) = (self.palette, self.lang);
        card(ui, p, |ui| {
            heading(ui, p, 17., l.t("Güncellemeler", "Updates"));
            self.update_choices(ui, true);
            if primary_button(ui, p, l.t("Tercihlerimi kaydet", "Save preferences")).clicked() {
                self.save_update_choices(ctx);
            }
        });
        ui.add_space(16.);
    }

    pub(super) fn update_banner(&mut self, ctx: &egui::Context) {
        if self.page == Page::Settings || self.sharing() {
            return;
        }
        let Some(release) = self.updates.status.available.as_ref() else {
            return;
        };
        let key = (release.tag.clone(), release.ready());
        if self.updates.dismissed.as_ref() == Some(&key) {
            return;
        }
        let (p, l) = (self.palette, self.lang);
        egui::TopBottomPanel::top("new_release")
            .frame(
                egui::Frame::none()
                    .fill(p.surface)
                    .inner_margin(egui::Margin::symmetric(20., 10.)),
            )
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let text = if key.1 {
                        l.t("Güncelleme hazır", "Update ready")
                    } else {
                        l.t("Yeni sürüm var", "Update available")
                    };
                    ui.label(RichText::new(format!("{text} · {}", key.0)).strong());
                    if plain_button(ui, l.t("İncele", "Review")).clicked() {
                        self.go_to(Page::Settings, ctx);
                    }
                    if plain_button(ui, l.t("Daha sonra", "Later")).clicked() {
                        self.updates.dismissed = Some(key);
                    }
                });
            });
    }

    pub(super) fn update_settings(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let (p, l) = (self.palette, self.lang);
        card(ui, p, |ui| {
            heading(ui, p, 15., l.t("Güncellemeler", "Updates"));
            let u = &self.updates;
            let when = u
                .status
                .last_check
                .and_then(|ts| time::OffsetDateTime::from_unix_timestamp(ts as i64).ok())
                .map(|t| {
                    format!(
                        "{:04}-{:02}-{:02} {:02}:{:02} UTC",
                        t.year(),
                        t.month() as u8,
                        t.day(),
                        t.hour(),
                        t.minute()
                    )
                })
                .unwrap_or_else(|| l.t("Henüz kontrol edilmedi", "Never checked").to_owned());
            note(
                ui,
                p,
                &format!(
                    "{} {}   ·   {} {}",
                    l.t("Sürüm", "Version"),
                    env!("CARGO_PKG_VERSION"),
                    l.t("Son kontrol", "Last check"),
                    when
                ),
            );
            if u.working {
                note(
                    ui,
                    p,
                    if u.status.checking_package() {
                        l.t(
                            "Paket indiriliyor veya doğrulanıyor…",
                            "Downloading or verifying the package…",
                        )
                    } else {
                        l.t("Güncelleme kontrol ediliyor…", "Checking for updates…")
                    },
                );
            } else if plain_button(ui, l.t("Güncellemeleri kontrol et", "Check for updates"))
                .clicked()
            {
                self.start_check(ctx, Action::Check);
            }
            if let Some(err) = self.updates.status.failure {
                ui.label(RichText::new(failure(l, err)).color(p.status_warn));
            } else if self.updates.status.available.is_none()
                && self.updates.status.last_check.is_some()
                && !self.updates.working
            {
                note(ui, p, l.t("Güncelsiniz.", "You're up to date."));
            }
            self.release_details(ui, ctx);
            separator(ui, p);
            let before = self.updates.editing;
            self.update_choices(ui, false);
            if self.updates.editing != before {
                self.save_update_choices(ctx);
            }
        });
    }

    fn release_details(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let (p, l) = (self.palette, self.lang);
        let u = &self.updates;
        let Some(r) = u.status.available.as_ref() else {
            return;
        };
        ui.add_space(6.);
        heading(ui, p, 15., &format!("Perdeon {}", r.tag));
        let notes = release_notes(&r.notes, l);
        if !notes.is_empty() {
            ui.collapsing(l.t("Değişiklik notları", "Release notes"), |ui| {
                ui.label(notes);
            });
        }
        if !u.store.channel.direct() || u.working {
            return;
        }
        if r.ready() {
            note(
                ui,
                p,
                l.t(
                    "İmza ve dosya doğrulandı. Paylaşımı bitirin ve karşı ekranı kontrol edin. Perdeon'dan çıktığınızda poster kapanır. Ardından yeni sürümü kurun.",
                    "Signature and file verified. End sharing and check the other screen. Quitting Perdeon removes the poster. Then install the update.",
                ),
            );
            if plain_button(ui, l.t("İndirilen dosyayı göster", "Show downloaded file")).clicked()
            {
                let store = u.store.clone();
                let release = r.clone();
                self.updates.working = true;
                self.in_background(ctx, move || {
                    BgEvent::VerifiedFolder(store.verified_directory(&release))
                });
            }
        } else if plain_button(ui, l.t("Güncellemeyi indir", "Download update")).clicked() {
            self.start_check(ctx, Action::Download(r.tag.clone()));
        }
    }
}

fn release_notes(notes: &str, lang: Lang) -> &str {
    let Some((en, tr)) = notes.split_once("\n## Türkçe") else {
        return notes.trim();
    };
    let section = if lang == Lang::Tr { tr } else { en };
    let (begin, end) = if lang == Lang::Tr {
        ("### Ne değişti", "### ")
    } else {
        ("## What changed", "## ")
    };
    section
        .split_once(begin)
        .map_or(section.trim(), |(_, body)| {
            body.split(end).next().unwrap_or(body).trim()
        })
}

fn failure(lang: Lang, reason: Failure) -> &'static str {
    match reason {
        Failure::Network => lang.t(
            "GitHub'a ulaşılamadı. Bağlantınızı kontrol edip yeniden deneyin.",
            "Couldn't reach GitHub. Check your connection and try again.",
        ),
        Failure::NoClient => lang.t(
            "Sistemde curl bulunamadı. Güncelleme için curl gerekiyor.",
            "System curl is unavailable. Checking for updates requires curl.",
        ),
        Failure::Storage => lang.t(
            "Güncelleme klasörüne yazılamadı.",
            "Couldn't write to the update folder.",
        ),
        Failure::Verification => lang.t(
            "İmza, dosya veya sürüm bilgisi doğrulanamadı. Kuruluma devam etmeyin.",
            "The signature, file or release could not be verified. Do not install it.",
        ),
        Failure::Busy => lang.t(
            "Güncelleme denetimi sürüyor.",
            "A check is already in progress.",
        ),
        Failure::Unavailable => lang.t(
            "Bu sürüm için doğrulanabilir bir paket yok.",
            "No verifiable package is available for this release.",
        ),
    }
}

#[test]
fn bilingual_release_notes_keep_the_selected_changes() {
    let text = "# Perdeon\n## What changed\nA new poster\n## Packages\n...\n## Türkçe\n### Ne değişti\nYeni poster\n### Paketler\n...";
    assert_eq!(release_notes(text, Lang::Tr), "Yeni poster");
    assert_eq!(release_notes(text, Lang::En), "A new poster");
    assert_eq!(release_notes("No headings", Lang::Tr), "No headings");
}
