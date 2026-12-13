use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use crate::settings::Platform;

const BUNDLE_EXTENSION: &str = "app";
const TRANSLOCATION_FOLDER: &str = "AppTranslocation";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManualReason {
    NoBundle,
    Translocated,
    ReadOnlyVolume,
    NotWritable,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    Writable,
    ManualOnly(ManualReason),
}

#[derive(Clone, PartialEq, Eq)]
pub struct PlacementFacts {
    pub bundle: Option<PathBuf>,
    pub parent_writable: Option<bool>,
    pub bundle_writable: Option<bool>,
    pub read_only_volume: Option<bool>,
}

fn is_translocated(bundle: &Path) -> bool {
    bundle
        .components()
        .any(|part| part.as_os_str() == TRANSLOCATION_FOLDER)
}

fn mac_placement(facts: &PlacementFacts) -> Placement {
    let (Some(bundle), Some(parent_writable), Some(bundle_writable), Some(read_only_volume)) = (
        facts.bundle.as_deref(),
        facts.parent_writable,
        facts.bundle_writable,
        facts.read_only_volume,
    ) else {
        return Placement::ManualOnly(ManualReason::Unknown);
    };
    if bundle.extension() != Some(OsStr::new(BUNDLE_EXTENSION)) {
        Placement::ManualOnly(ManualReason::NoBundle)
    } else if is_translocated(bundle) {
        Placement::ManualOnly(ManualReason::Translocated)
    } else if read_only_volume {
        Placement::ManualOnly(ManualReason::ReadOnlyVolume)
    } else if parent_writable && bundle_writable {
        Placement::Writable
    } else {
        Placement::ManualOnly(ManualReason::NotWritable)
    }
}

fn windows_placement(facts: &PlacementFacts) -> Placement {
    match facts.parent_writable {
        Some(true) => Placement::Writable,
        Some(false) => Placement::ManualOnly(ManualReason::NotWritable),
        None => Placement::ManualOnly(ManualReason::Unknown),
    }
}

pub fn placement(facts: &PlacementFacts, platform: Platform) -> Placement {
    match platform {
        Platform::MacOs => mac_placement(facts),
        Platform::Windows => windows_placement(facts),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ManualReason::{NoBundle, NotWritable, ReadOnlyVolume, Translocated, Unknown};
    use Placement::{ManualOnly, Writable};

    fn installed() -> PlacementFacts {
        PlacementFacts {
            bundle: Some(PathBuf::from("/Applications/Glintshot.app")),
            parent_writable: Some(true),
            bundle_writable: Some(true),
            read_only_volume: Some(false),
        }
    }

    fn at(bundle: &str) -> PlacementFacts {
        PlacementFacts {
            bundle: Some(PathBuf::from(bundle)),
            ..installed()
        }
    }

    #[test]
    fn a_mac_app_replaces_itself_only_from_a_writable_place() {
        let translocated = "/private/var/folders/x1/T/AppTranslocation/0A1B/d/Glintshot.app";
        let table = [
            ("writable", installed(), Writable),
            (
                "own folder whose name only resembles translocation",
                at("/Users/test/AppTranslocation2/Glintshot.app"),
                Writable,
            ),
            (
                "parent not writable",
                PlacementFacts {
                    parent_writable: Some(false),
                    ..installed()
                },
                ManualOnly(NotWritable),
            ),
            (
                "bundle not writable",
                PlacementFacts {
                    bundle_writable: Some(false),
                    ..installed()
                },
                ManualOnly(NotWritable),
            ),
            (
                "disk image",
                PlacementFacts {
                    parent_writable: Some(false),
                    bundle_writable: Some(false),
                    read_only_volume: Some(true),
                    ..at("/Volumes/Glintshot/Glintshot.app")
                },
                ManualOnly(ReadOnlyVolume),
            ),
            ("translocated", at(translocated), ManualOnly(Translocated)),
            (
                "path without .app",
                at("/Users/test/glintshot/target/debug"),
                ManualOnly(NoBundle),
            ),
        ];
        for (name, facts, expected) in table {
            assert_eq!(placement(&facts, Platform::MacOs), expected, "{name}");
        }
    }

    #[test]
    fn one_unknown_fact_is_enough_to_refuse() {
        let table = [
            (
                "bundle",
                PlacementFacts {
                    bundle: None,
                    ..installed()
                },
            ),
            (
                "parent_writable",
                PlacementFacts {
                    parent_writable: None,
                    ..installed()
                },
            ),
            (
                "bundle_writable",
                PlacementFacts {
                    bundle_writable: None,
                    ..installed()
                },
            ),
            (
                "read_only_volume",
                PlacementFacts {
                    read_only_volume: None,
                    ..installed()
                },
            ),
        ];
        for (name, facts) in table {
            assert_eq!(
                placement(&facts, Platform::MacOs),
                ManualOnly(Unknown),
                "{name}"
            );
        }
    }

    #[test]
    fn a_windows_app_needs_only_a_writable_folder() {
        for (parent_writable, expected) in [
            (Some(true), Writable),
            (Some(false), ManualOnly(NotWritable)),
            (None, ManualOnly(Unknown)),
        ] {
            let facts = PlacementFacts {
                bundle: None,
                parent_writable,
                bundle_writable: None,
                read_only_volume: None,
            };
            assert_eq!(
                placement(&facts, Platform::Windows),
                expected,
                "{parent_writable:?}"
            );
        }
    }
}
