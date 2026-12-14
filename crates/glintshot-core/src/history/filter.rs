use crate::clipboard::ClipboardFormat;
use crate::settings::ExcludedApp;
use crate::system::AppIdentity;

use super::managers::{is_password_manager, same_app};
use super::markers::is_private;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sources {
    pub apps: Vec<AppIdentity>,
    pub complete: bool,
}

#[derive(Clone, Copy)]
pub struct FilterInput<'a> {
    pub enabled: bool,
    pub sources: &'a Sources,
    pub skip_managers: bool,
    pub excluded: &'a [ExcludedApp],
    pub formats: &'a [ClipboardFormat],
    pub can_include: Option<&'a [u8]>,
    pub own_write: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Skip {
    Disabled,
    ExcludedApp,
    UnknownSource,
    PrivacyMarker,
    OwnWrite,
}

pub fn filter(input: &FilterInput<'_>) -> Result<(), Skip> {
    if !input.enabled {
        return Err(Skip::Disabled);
    }
    check_sources(input)?;
    if is_private(input.formats, input.can_include) {
        return Err(Skip::PrivacyMarker);
    }
    if input.own_write {
        return Err(Skip::OwnWrite);
    }
    Ok(())
}

fn check_sources(input: &FilterInput<'_>) -> Result<(), Skip> {
    if !input.skip_managers && input.excluded.is_empty() {
        return Ok(());
    }
    let mut all_known = input.sources.complete;
    for app in &input.sources.apps {
        match app.app_id.as_deref().filter(|id| !id.trim().is_empty()) {
            Some(id) if is_excluded(id, input) => return Err(Skip::ExcludedApp),
            Some(_) => {}
            None => all_known = false,
        }
    }
    if all_known {
        Ok(())
    } else {
        Err(Skip::UnknownSource)
    }
}

fn is_excluded(app_id: &str, input: &FilterInput<'_>) -> bool {
    (input.skip_managers && is_password_manager(app_id))
        || input
            .excluded
            .iter()
            .any(|listed| same_app(&listed.id, app_id))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FINDER: &str = "com.apple.finder";
    const CAN_INCLUDE: &str = "CanIncludeInClipboardHistory";

    struct Copied {
        enabled: bool,
        sources: Sources,
        skip_managers: bool,
        excluded: Vec<ExcludedApp>,
        formats: Vec<ClipboardFormat>,
        can_include: Option<Vec<u8>>,
        own_write: bool,
    }

    impl Copied {
        fn from(app_ids: &[Option<&str>]) -> Self {
            Self {
                enabled: true,
                sources: Sources {
                    apps: app_ids.iter().map(|id| app(*id)).collect(),
                    complete: true,
                },
                skip_managers: true,
                excluded: Vec::new(),
                formats: vec![ClipboardFormat::PlainText],
                can_include: None,
                own_write: false,
            }
        }

        fn listed(mut self, id: &str) -> Self {
            self.excluded
                .push(ExcludedApp::new(id.to_owned(), "Listed".to_owned()));
            self
        }

        fn managers(mut self, skip: bool) -> Self {
            self.skip_managers = skip;
            self
        }

        fn incomplete(mut self) -> Self {
            self.sources.complete = false;
            self
        }

        fn with_format(mut self, name: &str) -> Self {
            self.formats.push(ClipboardFormat::Custom(name.to_owned()));
            self
        }

        fn can_include(mut self, bytes: &[u8]) -> Self {
            self.can_include = Some(bytes.to_vec());
            self
        }

        fn filter(&self) -> Result<(), Skip> {
            filter(&FilterInput {
                enabled: self.enabled,
                sources: &self.sources,
                skip_managers: self.skip_managers,
                excluded: &self.excluded,
                formats: &self.formats,
                can_include: self.can_include.as_deref(),
                own_write: self.own_write,
            })
        }
    }

    fn app(id: Option<&str>) -> AppIdentity {
        AppIdentity {
            pid: 1,
            name: "App".to_owned(),
            app_id: id.map(str::to_owned),
        }
    }

    #[test]
    fn filter_order() {
        let mut copied = Copied::from(&[Some("com.bitwarden.desktop"), None])
            .with_format("org.nspasteboard.ConcealedType");
        copied.enabled = false;
        copied.own_write = true;
        assert_eq!(copied.filter(), Err(Skip::Disabled));

        copied.enabled = true;
        assert_eq!(copied.filter(), Err(Skip::ExcludedApp));

        copied.sources.apps.remove(0);
        assert_eq!(copied.filter(), Err(Skip::UnknownSource));

        copied.sources.apps = vec![app(Some(FINDER))];
        assert_eq!(copied.filter(), Err(Skip::PrivacyMarker));

        copied.formats = vec![ClipboardFormat::PlainText];
        assert_eq!(copied.filter(), Err(Skip::OwnWrite));

        copied.own_write = false;
        assert_eq!(copied.filter(), Ok(()));
    }

    #[test]
    fn filter_markers() {
        for name in [
            "org.nspasteboard.ConcealedType",
            "org.nspasteboard.TransientType",
            "org.nspasteboard.AutoGeneratedType",
            "com.agilebits.onepassword",
            "ExcludeClipboardContentFromMonitorProcessing",
            "Clipboard Viewer Ignore",
            "CLIPBOARD VIEWER IGNORE",
        ] {
            let copied = Copied::from(&[Some(FINDER)]).with_format(name);
            assert_eq!(copied.filter(), Err(Skip::PrivacyMarker), "{name}");
        }
        let unrelated = Copied::from(&[Some(FINDER)]).with_format("com.apple.webarchive");
        assert_eq!(unrelated.filter(), Ok(()));
    }

    #[test]
    fn filter_can_include_value() {
        for (value, expected) in [
            (&[1, 0, 0, 0][..], Ok(())),
            (&[0, 0, 0, 1], Ok(())),
            (&[0, 0, 0, 0], Err(Skip::PrivacyMarker)),
            (&[0, 0, 0, 0, 1], Err(Skip::PrivacyMarker)),
            (&[1, 0, 0], Err(Skip::PrivacyMarker)),
        ] {
            let copied = Copied::from(&[Some(FINDER)])
                .with_format(CAN_INCLUDE)
                .can_include(value);
            assert_eq!(copied.filter(), expected, "{value:?}");
        }
        let unread = Copied::from(&[Some(FINDER)]).with_format(CAN_INCLUDE);
        assert_eq!(unread.filter(), Err(Skip::PrivacyMarker));
    }

    #[test]
    fn filter_managers() {
        for id in [
            "com.1password.1password",
            "com.agilebits.onepassword7",
            "com.bitwarden.desktop",
            "org.keepassxc.keepassxc",
            "org.keepassx.keepassxc",
            "com.dashlane.dashlanephonefinal",
            "com.lastpass.LastPass",
            "com.lastpass.lastpassmacdesktop",
            "com.apple.keychainaccess",
            "me.proton.pass.electron",
            "in.sinew.Enpass-Desktop",
            r"C:\Users\me\AppData\Local\1Password\app\8\1Password.exe",
        ] {
            let on = Copied::from(&[Some(id)]);
            assert_eq!(on.filter(), Err(Skip::ExcludedApp), "{id}");
            assert_eq!(on.managers(false).filter(), Ok(()), "{id}");
        }
    }

    #[test]
    fn filter_any_source_app() {
        let listed = "com.example.Vault";
        for ids in [
            [Some(listed), Some(FINDER), Some("a.b")],
            [Some(FINDER), Some(listed), Some("a.b")],
            [Some(FINDER), Some("a.b"), Some(listed)],
            [Some(listed), None, None],
        ] {
            let copied = Copied::from(&ids).managers(false).listed(listed);
            assert_eq!(copied.filter(), Err(Skip::ExcludedApp), "{ids:?}");
        }
    }

    #[test]
    fn filter_compares_bundle_ids_exactly_and_exe_names_without_case() {
        for (listed, source, expected) in [
            ("com.example.Vault", "com.example.vault", Ok(())),
            ("com.example.Vault", "com.example.Vault2", Ok(())),
            (
                r"C:\Apps\Vault.exe",
                r"D:\Other\VAULT.EXE",
                Err(Skip::ExcludedApp),
            ),
            ("vault.exe", r"C:\Apps\Vault.exe", Err(Skip::ExcludedApp)),
            (r"C:\Apps\Vault.exe", r"C:\Apps\MyVault.exe", Ok(())),
        ] {
            let copied = Copied::from(&[Some(source)]).managers(false).listed(listed);
            assert_eq!(copied.filter(), expected, "{listed} against {source}");
        }
    }

    #[test]
    fn filter_unknown_source() {
        let without_id = || Copied::from(&[Some(FINDER), None]);
        let blank_id = || Copied::from(&[Some(" ")]);
        let gap = || Copied::from(&[Some(FINDER)]).incomplete();
        for copied in [without_id(), blank_id(), gap()] {
            assert_eq!(copied.filter(), Err(Skip::UnknownSource));
            assert_eq!(copied.managers(false).filter(), Ok(()));
        }
        for copied in [without_id(), gap()] {
            let only_list = copied.managers(false).listed("com.example.Vault");
            assert_eq!(only_list.filter(), Err(Skip::UnknownSource));
        }
        assert_eq!(Copied::from(&[]).filter(), Ok(()));
        assert_eq!(
            Copied::from(&[]).incomplete().filter(),
            Err(Skip::UnknownSource)
        );
    }
}
