use crate::config::UiLanguage;

/// Etkin arayüz dili (TR / EN).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Tr,
    En,
}

impl Lang {
    pub fn resolve(pref: UiLanguage) -> Self {
        if pref.is_turkish() {
            Self::Tr
        } else {
            Self::En
        }
    }

    pub fn t(self, tr: &'static str, en: &'static str) -> &'static str {
        match self {
            Self::Tr => tr,
            Self::En => en,
        }
    }
}
