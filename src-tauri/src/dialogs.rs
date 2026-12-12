use glintshot_core::i18n::resolve;
use glintshot_core::settings::LanguagePref;
use tauri::{AppHandle, Runtime};
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};

use crate::{i18n, platform};

struct StartupFailedText {
    title: String,
    body: String,
}

type OnClosed = Box<dyn FnOnce() + Send>;

pub fn startup_failed<R: Runtime>(app: &AppHandle<R>) {
    if let Err(error) = platform::activate_app(app) {
        tracing::warn!(code = "startup_dialog_activate_failed", error = %error);
    }
    let exiting = app.clone();
    show_startup_failed(
        i18n::system_locale().as_deref(),
        |text, on_closed| {
            app.dialog()
                .message(text.body)
                .title(text.title)
                .kind(MessageDialogKind::Error)
                .show(move |_confirmed| on_closed());
        },
        move || exiting.exit(1),
    );
}

fn show_startup_failed(
    system_locale: Option<&str>,
    show: impl FnOnce(StartupFailedText, OnClosed),
    exit: impl FnOnce() + Send + 'static,
) {
    match i18n::translator(resolve(&LanguagePref::System, system_locale)) {
        Ok(translator) => show(
            StartupFailedText {
                title: translator.t("dialog.startupFailed.title"),
                body: translator.t("dialog.startupFailed.body"),
            },
            Box::new(exit),
        ),
        Err(error) => {
            tracing::error!(code = "startup_dialog_text_failed", error = %error);
            exit();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    #[test]
    fn startup_failure_shows_dialog() {
        for (locale, title, body) in [
            (
                Some("en-US"),
                "Glintshot couldn't start",
                "The app data folder can't be read or written.",
            ),
            (
                Some("tr-TR"),
                "Glintshot başlatılamadı",
                "Uygulama veri klasörü okunamıyor veya yazılamıyor.",
            ),
            (
                None,
                "Glintshot couldn't start",
                "The app data folder can't be read or written.",
            ),
        ] {
            let exits = Arc::new(AtomicUsize::new(0));
            let counter = Arc::clone(&exits);
            let mut shown = None;
            show_startup_failed(
                locale,
                |text, on_closed| shown = Some((text, on_closed)),
                move || {
                    counter.fetch_add(1, Ordering::SeqCst);
                },
            );
            assert_eq!(exits.load(Ordering::SeqCst), 0, "{locale:?}");
            let (text, on_closed) = shown.unwrap();
            assert_eq!((text.title.as_str(), text.body.as_str()), (title, body));
            on_closed();
            assert_eq!(exits.load(Ordering::SeqCst), 1, "{locale:?}");
        }
    }
}
