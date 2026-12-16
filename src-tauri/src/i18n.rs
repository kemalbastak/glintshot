use glintshot_core::i18n::{Catalog, I18nError, Locale, Translator};

const EN_JSON: &str = include_str!("../../src/locales/en.json");
const TR_JSON: &str = include_str!("../../src/locales/tr.json");

pub const RUST_KEYS: &[&str] = &[
    "tray.header",
    "tray.updateReady",
    "tray.captureArea",
    "tray.captureFull",
    "tray.recaptureLast",
    "tray.captureText",
    "tray.clipboardHistory",
    "tray.pasteNextQueued",
    "tray.recentCaptures",
    "tray.recentItem",
    "tray.showAll",
    "tray.settings",
    "tray.quit",
    "tray.warn.shortcuts",
    "tray.warn.permission",
    "time.justNow",
    "time.minutesAgo",
    "time.hoursAgo",
    "time.daysAgo",
    "window.settings",
    "window.onboarding",
    "menu.edit",
    "dialog.startupFailed.title",
    "dialog.startupFailed.body",
    "dialog.unsaved.title",
    "dialog.unsaved.body",
    "dialog.unsaved.save",
    "dialog.unsaved.discard",
    "dialog.unsaved.cancel",
    "dialog.quit.title",
    "dialog.quit.body",
    "dialog.quit.confirm",
    "dialog.quit.cancel",
    "pin.copy",
    "pin.save",
    "pin.edit",
    "pin.close",
    "pin.image",
];

pub fn catalog(locale: Locale) -> Result<Catalog, I18nError> {
    Catalog::from_json(match locale {
        Locale::En => EN_JSON,
        Locale::Tr => TR_JSON,
    })
}

pub fn translator(locale: Locale) -> Result<Translator, I18nError> {
    let en = catalog(Locale::En)?;
    let active = match locale {
        Locale::En => en.clone(),
        Locale::Tr => catalog(Locale::Tr)?,
    };
    Ok(Translator::new(en, active, locale))
}

pub fn system_locale() -> Option<String> {
    sys_locale::get_locale()
}

pub fn system_languages() -> Vec<String> {
    sys_locale::get_locales().collect()
}
