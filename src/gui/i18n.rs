use crate::config::UiLanguage;

/// Etkin arayüz dili (TR / EN).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Tr,
    En,
}

impl Lang {
    pub(super) fn exposure_warning(self) -> &'static str {
        self.t(
            "Perdeon çökerse poster kaybolabilir veya paylaşım sürebilir. Özel bilgileri açmadan önce karşı ekranı kontrol edin.",
            "If Perdeon crashes, the poster may disappear or sharing may continue. Check the other screen before opening private information.",
        )
    }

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
