use std::path::PathBuf;
use std::sync::{Arc, PoisonError};

use glintshot_core::editor::CloseChoice;
use glintshot_core::i18n::{Translator, resolve};
use glintshot_core::settings::LanguagePref;
use glintshot_core::ui_port::UiError;
use tauri::{AppHandle, Manager, Runtime};
use tauri_plugin_dialog::{
    DialogExt, MessageDialogButtons, MessageDialogKind, MessageDialogResult,
};

use crate::main_thread::TauriMainThread;
use crate::window_manager::{IMAGE_EXTENSIONS, IMAGE_FILTER, ask_on_main, chosen_path};
use crate::{i18n, managed_state, platform};

pub trait Dialogs: Send + Sync {
    fn unsaved(&self, owner: &str, title: &str) -> CloseChoice;
    fn quit_unsaved(&self, count: usize) -> bool;
    fn save_as(&self, owner: &str, file_name: &str) -> Option<PathBuf>;
}

pub fn managed<R: Runtime>(app: &AppHandle<R>) -> Option<Arc<dyn Dialogs>> {
    let dialogs = app
        .try_state::<Arc<dyn Dialogs>>()
        .map(|dialogs| Arc::clone(&dialogs));
    if dialogs.is_none() {
        tracing::warn!(code = "dialogs_missing");
    }
    dialogs
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnsavedText {
    pub title: String,
    pub body: String,
    pub save: String,
    pub discard: String,
    pub cancel: String,
}

impl UnsavedText {
    pub fn new(translator: &Translator, name: &str) -> Self {
        Self {
            title: translator.t("dialog.unsaved.title"),
            body: translator.t_with("dialog.unsaved.body", &[("name", name)]),
            save: translator.t("dialog.unsaved.save"),
            discard: translator.t("dialog.unsaved.discard"),
            cancel: translator.t("dialog.unsaved.cancel"),
        }
    }

    pub fn choice(&self, result: &MessageDialogResult) -> CloseChoice {
        match result {
            MessageDialogResult::Yes => CloseChoice::Save,
            MessageDialogResult::No => CloseChoice::Discard,
            MessageDialogResult::Custom(label) if *label == self.save => CloseChoice::Save,
            MessageDialogResult::Custom(label) if *label == self.discard => CloseChoice::Discard,
            MessageDialogResult::Custom(_)
            | MessageDialogResult::Ok
            | MessageDialogResult::Cancel => CloseChoice::Cancel,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuitText {
    pub title: String,
    pub body: String,
    pub confirm: String,
    pub cancel: String,
}

impl QuitText {
    pub fn new(translator: &Translator, count: usize) -> Self {
        let count = u64::try_from(count).unwrap_or(u64::MAX);
        Self {
            title: translator.t("dialog.quit.title"),
            body: translator.tn("dialog.quit.body", count),
            confirm: translator.t("dialog.quit.confirm"),
            cancel: translator.t("dialog.quit.cancel"),
        }
    }
}

pub struct NativeDialogs<R: Runtime> {
    app: AppHandle<R>,
    runner: TauriMainThread,
}

impl<R: Runtime> NativeDialogs<R> {
    pub fn new(app: AppHandle<R>) -> Self {
        let runner = TauriMainThread::new(app.clone());
        Self { app, runner }
    }

    fn text<T>(&self, make: impl FnOnce(&Translator) -> T) -> Option<T> {
        let state = managed_state(&self.app)?;
        let translator = state
            .translator
            .read()
            .unwrap_or_else(PoisonError::into_inner);
        Some(make(&translator))
    }
}

fn window_missing(label: String) -> UiError {
    UiError::WindowMissing { label }
}

impl<R: Runtime> Dialogs for NativeDialogs<R> {
    fn unsaved(&self, owner: &str, title: &str) -> CloseChoice {
        let Some(text) = self.text(|translator| UnsavedText::new(translator, title)) else {
            return CloseChoice::Cancel;
        };
        let app = self.app.clone();
        let label = owner.to_owned();
        let shown = text.clone();
        let asked = ask_on_main(
            &self.runner,
            "unsaved_dialog",
            Box::new(|| true),
            move |answer| {
                let parent = app
                    .get_webview_window(&label)
                    .ok_or_else(|| window_missing(label))?;
                app.dialog()
                    .message(shown.body)
                    .title(shown.title)
                    .kind(MessageDialogKind::Warning)
                    .buttons(MessageDialogButtons::YesNoCancelCustom(
                        shown.save,
                        shown.discard,
                        shown.cancel,
                    ))
                    .parent(&parent)
                    .show_with_result(answer);
                Ok(())
            },
        );
        match asked {
            Ok(Some(result)) => text.choice(&result),
            Ok(None) => CloseChoice::Cancel,
            Err(error) => {
                tracing::warn!(code = "unsaved_dialog_failed", error = %error);
                CloseChoice::Cancel
            }
        }
    }

    fn quit_unsaved(&self, count: usize) -> bool {
        let Some(text) = self.text(|translator| QuitText::new(translator, count)) else {
            return false;
        };
        self.app
            .dialog()
            .message(text.body)
            .title(text.title)
            .kind(MessageDialogKind::Warning)
            .buttons(MessageDialogButtons::OkCancelCustom(
                text.confirm,
                text.cancel,
            ))
            .blocking_show()
    }

    fn save_as(&self, owner: &str, file_name: &str) -> Option<PathBuf> {
        let app = self.app.clone();
        let label = owner.to_owned();
        let name = file_name.to_owned();
        let asked = ask_on_main(
            &self.runner,
            "save_as_dialog",
            Box::new(|| true),
            move |answer| {
                let parent = app
                    .get_webview_window(&label)
                    .ok_or_else(|| window_missing(label))?;
                app.dialog()
                    .file()
                    .set_parent(&parent)
                    .set_file_name(name)
                    .add_filter(IMAGE_FILTER, &IMAGE_EXTENSIONS)
                    .save_file(answer);
                Ok(())
            },
        );
        match asked.and_then(|chosen| chosen_path("save_as_dialog", chosen.flatten())) {
            Ok(path) => path,
            Err(error) => {
                tracing::warn!(code = "save_as_dialog_failed", error = %error);
                None
            }
        }
    }
}

pub struct StartupFailed;

struct StartupFailedText {
    title: String,
    body: String,
}

type OnClosed = Box<dyn FnOnce() + Send>;

pub fn startup_failed<R: Runtime>(app: &AppHandle<R>) {
    app.manage(StartupFailed);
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

    use glintshot_core::i18n::Locale;

    use super::*;

    fn custom(label: &str) -> MessageDialogResult {
        MessageDialogResult::Custom(label.to_owned())
    }

    #[test]
    fn unsaved_dialog_names_the_image_and_maps_its_three_buttons() {
        for (locale, title, body, labels) in [
            (
                Locale::En,
                "Save changes?",
                "\"shot 1.png\" has changes that are not saved.",
                ["Save", "Don't save", "Cancel"],
            ),
            (
                Locale::Tr,
                "Değişiklikler kaydedilsin mi?",
                "\"shot 1.png\" içinde kaydedilmemiş değişiklikler var.",
                ["Kaydet", "Kaydetme", "İptal"],
            ),
        ] {
            let translator = i18n::translator(locale).unwrap();
            let text = UnsavedText::new(&translator, "shot 1.png");
            assert_eq!((text.title.as_str(), text.body.as_str()), (title, body));
            assert_eq!(
                [
                    text.save.as_str(),
                    text.discard.as_str(),
                    text.cancel.as_str()
                ],
                labels
            );
            assert_ne!(text.save, text.discard);
            assert_ne!(text.save, text.cancel);
            assert_ne!(text.discard, text.cancel);
            let cases = [
                (custom(labels[0]), CloseChoice::Save),
                (custom(labels[1]), CloseChoice::Discard),
                (custom(labels[2]), CloseChoice::Cancel),
                (custom("something else"), CloseChoice::Cancel),
                (MessageDialogResult::Yes, CloseChoice::Save),
                (MessageDialogResult::No, CloseChoice::Discard),
                (MessageDialogResult::Cancel, CloseChoice::Cancel),
                (MessageDialogResult::Ok, CloseChoice::Cancel),
            ];
            for (result, choice) in cases {
                assert_eq!(text.choice(&result), choice, "{locale:?} {result:?}");
            }
        }
    }

    #[test]
    fn quit_dialog_counts_the_unsaved_images() {
        let en = i18n::translator(Locale::En).unwrap();
        let tr = i18n::translator(Locale::Tr).unwrap();
        let one = QuitText::new(&en, 1);
        assert_eq!(one.title, "Quit Glintshot?");
        assert_eq!(one.body, "1 image has unsaved changes.");
        assert_eq!(one.confirm, "Quit without saving");
        assert_eq!(one.cancel, "Cancel");
        assert_eq!(QuitText::new(&en, 2).body, "2 images have unsaved changes.");
        let two = QuitText::new(&tr, 2);
        assert_eq!(two.title, "Glintshot'tan çıkılsın mı?");
        assert_eq!(two.body, "2 görüntüde kaydedilmemiş değişiklik var.");
        assert_eq!(two.confirm, "Kaydetmeden çık");
        assert_eq!(two.cancel, "İptal");
        assert_ne!(two.confirm, two.cancel);
    }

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
