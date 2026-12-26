//! User-facing language selection and the human titles of every check.
//!
//! Console text is bilingual (Turkish by default); the `detail` strings inside the JSON report are
//! always English because engineers read them.

use clap::ValueEnum;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, ValueEnum)]
pub enum Lang {
    #[default]
    Tr,
    En,
}

impl Lang {
    pub fn pick<'a>(self, tr: &'a str, en: &'a str) -> &'a str {
        match self {
            Self::Tr => tr,
            Self::En => en,
        }
    }

    /// Word the user has to type before the display layout may be touched.
    pub fn consent_word(self) -> &'static str {
        self.pick("EVET", "YES")
    }
}

/// `(id, Turkish title, English title)` for every check the harness can emit. Titles name the
/// subject, not the outcome, so they read correctly next to both a pass and a failure.
const TITLES: &[(&str, &str, &str)] = &[
    (
        "binary_version",
        "Programın açılması ve sürümü",
        "Binary start and version",
    ),
    ("config_schema", "Ayar şeması", "Configuration schema"),
    (
        "capabilities",
        "Sistem yeteneklerinin okunması",
        "Runtime capabilities",
    ),
    ("displays", "Ekranların tanınması", "Display discovery"),
    ("diagnose", "Tanılama raporu", "Diagnostics"),
    ("poster_preview", "Poster önizlemesi", "Poster preview"),
    (
        "config_roundtrip",
        "Ayar değişikliği ve birebir geri alma",
        "Config change and byte-exact rollback",
    ),
    (
        "mcp_contract",
        "Yapay zekâ bağlantısı (MCP)",
        "MCP server contract",
    ),
    (
        "unicode_config_path",
        "Türkçe karakterli ve boşluklu klasör",
        "Unicode and spaces in the config path",
    ),
    (
        "user_config_untouched",
        "Kendi ayar dosyanızın korunması",
        "Your own config file left alone",
    ),
    (
        "no_leftover_process",
        "Arkada program bırakmama",
        "No daemon left behind",
    ),
    (
        "test_config_valid",
        "Test ayarının geçerliliği",
        "Isolated test config",
    ),
    (
        "daemon_start",
        "Test kopyasının başlaması",
        "Isolated daemon start",
    ),
    (
        "poster_shown",
        "Test posterinin ikinci ekranda açılması",
        "Poster on the second display",
    ),
    (
        "poster_unsupported_honest",
        "Desteklenmeyen poster için dürüst hata mesajı",
        "Honest error for an unsupported poster",
    ),
    ("mirror_on", "Yansıtmanın açılması", "Mirroring on"),
    (
        "mirror_native_changed",
        "Yansıtmanın işletim sisteminden doğrulanması",
        "Mirroring confirmed by the OS",
    ),
    (
        "mirror_auto_return",
        "Yansıtmanın kendiliğinden kapanması",
        "Automatic return from mirroring",
    ),
    (
        "mirror_unsupported_honest",
        "Desteklenmeyen yansıtma için dürüst hata mesajı",
        "Honest error for unsupported mirroring",
    ),
    ("daemon_quit", "Programın düzgün kapanması", "Clean quit"),
    (
        "native_layout_after_quit",
        "Ekran düzeninin ilk haline dönmesi",
        "Native layout after quit",
    ),
    (
        "crash_drill",
        "Ani kapanmadan sonra yeniden başlama",
        "Restart after a crash",
    ),
    (
        "crash_native_layout",
        "Ani kapanma sonrası düzenin kurtarılması",
        "Native layout after a crash",
    ),
    (
        "rescue_drill",
        "Kurtarma aracının çalışması",
        "Rescue tool run",
    ),
    (
        "rescue_native_layout",
        "Kurtarma aracıyla düzenin geri gelmesi",
        "Native layout after the rescue tool",
    ),
    (
        "watchdog_idle",
        "Güvenlik bekçisinin boşta kalması",
        "Watchdog not needed",
    ),
    (
        "pointer_confined",
        "İmleç sınırının açılması",
        "Pointer confinement on",
    ),
    (
        "pointer_permission_honest",
        "Eksik imleç izni için dürüst bilgi",
        "Honest status for a missing pointer permission",
    ),
    (
        "pointer_unsupported_honest",
        "Desteklenmeyen imleç sınırı için dürüst bilgi",
        "Honest status for unsupported confinement",
    ),
    (
        "pointer_released",
        "İmleç sınırının kendiliğinden kalkması",
        "Automatic pointer release",
    ),
    (
        "human_poster_visible",
        "Gözleminiz: posterin görünmesi",
        "You: poster visible",
    ),
    (
        "human_main_usable",
        "Gözleminiz: ana ekranın kullanılabilmesi",
        "You: main display usable",
    ),
    (
        "human_mirror_seen",
        "Gözleminiz: yansıtmanın görünmesi",
        "You: mirrored picture visible",
    ),
    (
        "human_desktop_normal",
        "Gözleminiz: simge ve pencerelerin yerinde olması",
        "You: icons and windows in place",
    ),
    (
        "human_pointer_blocked",
        "Gözleminiz: imlecin poster ekranına geçememesi",
        "You: pointer kept out of the poster display",
    ),
    (
        "human_pointer_free",
        "Gözleminiz: imlecin sonra serbest kalması",
        "You: pointer free afterwards",
    ),
    (
        "stage_interrupted",
        "Testin yarıda kesilmesi",
        "Stage interrupted",
    ),
    (
        "internal_error",
        "Test aracında beklenmeyen hata",
        "Unexpected harness error",
    ),
];

/// Human title for a check id; falls back to the id so an unknown check is never silently blank.
pub fn title(id: &str, lang: Lang) -> &str {
    TITLES
        .iter()
        .find(|(known, _, _)| *known == id)
        .map_or(id, |(_, tr, en)| match lang {
            Lang::Tr => tr,
            Lang::En => en,
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn titles_are_unique_and_complete_in_both_languages() {
        let mut seen = HashSet::new();
        for (id, tr, en) in TITLES {
            assert!(seen.insert(id), "duplicate title for {id}");
            assert!(!tr.is_empty() && !en.is_empty());
        }
    }

    /// Every id used in the sources must have a title, or the tester sees a bare identifier.
    #[test]
    fn every_emitted_check_has_a_title() {
        let sources = [
            include_str!("guarded.rs"),
            include_str!("main.rs"),
            include_str!("stages/layout.rs"),
            include_str!("stages/pointer.rs"),
            include_str!("stages/readonly.rs"),
        ];
        for (id, _, _) in TITLES {
            let quoted = format!("\"{id}\"");
            assert!(
                sources.iter().any(|s| s.contains(&quoted)),
                "unused title {id}"
            );
        }
        let emitted = sources.iter().flat_map(|s| s.split('"')).filter(|t| {
            t.starts_with("human_") && t.len() > 6 || t.ends_with("_honest") && t.len() > 7
        });
        for id in emitted {
            assert_ne!(title(id, Lang::En), id, "no title for {id}");
        }
    }

    #[test]
    fn unknown_check_falls_back_to_its_id() {
        assert_eq!(title("brand_new_check", Lang::Tr), "brand_new_check");
        assert_eq!(title("daemon_quit", Lang::Tr), "Programın düzgün kapanması");
    }
}
