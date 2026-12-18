use glintshot_core::system::UrlOpener;
use serde::Deserialize;

use crate::commands::CommandResult;
use crate::error::{CommandError, ErrorCode};

pub const REPOSITORY: Option<&str> = Some("https://github.com/kemalbastak/glintshot");

const HOST: &str = "https://github.com/";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LinkId {
    Source,
    Issues,
    Translate,
    Release,
}

fn is_owner(part: &str) -> bool {
    !part.is_empty()
        && part
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

fn is_repository_name(part: &str) -> bool {
    !matches!(part, "" | "." | "..")
        && part
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
}

fn is_repository(address: &str) -> bool {
    address
        .strip_prefix(HOST)
        .and_then(|path| path.split_once('/'))
        .is_some_and(|(owner, name)| is_owner(owner) && is_repository_name(name))
}

fn page(id: LinkId) -> &'static str {
    match id {
        LinkId::Source => "",
        LinkId::Issues => "/issues",
        LinkId::Translate => "/tree/main/src/locales",
        LinkId::Release => "/releases/latest",
    }
}

pub fn link_url(repository: Option<&str>, id: LinkId) -> Option<String> {
    repository
        .filter(|address| is_repository(address))
        .map(|address| format!("{address}{}", page(id)))
}

pub fn open(repository: Option<&str>, id: LinkId, opener: &dyn UrlOpener) -> CommandResult<()> {
    let url = link_url(repository, id).ok_or_else(CommandError::not_found)?;
    opener.open(&url).map_err(|error| {
        tracing::warn!(code = "open_link_failed", error = %error);
        CommandError::new(ErrorCode::Unsupported)
    })
}

#[cfg(test)]
mod tests {
    use glintshot_core::errors::PlatformError;
    use glintshot_core::system::mock::MockOpener;

    use super::*;

    const ADDRESS: &str = "https://github.com/some-owner/some.repo_1";
    const ALL: [(LinkId, &str); 4] = [
        (LinkId::Source, ADDRESS),
        (
            LinkId::Issues,
            "https://github.com/some-owner/some.repo_1/issues",
        ),
        (
            LinkId::Translate,
            "https://github.com/some-owner/some.repo_1/tree/main/src/locales",
        ),
        (
            LinkId::Release,
            "https://github.com/some-owner/some.repo_1/releases/latest",
        ),
    ];

    #[test]
    fn each_link_opens_exactly_its_page_once() {
        for (id, url) in ALL {
            let opener = MockOpener::default();
            assert_eq!(open(Some(ADDRESS), id, &opener), Ok(()));
            assert_eq!(opener.opened(), [url]);
        }
    }

    #[test]
    fn without_a_repository_there_is_nothing_to_open() {
        for (id, _) in ALL {
            let opener = MockOpener::default();
            assert_eq!(open(None, id, &opener), Err(CommandError::not_found()));
            assert_eq!(opener.opened(), [""; 0]);
        }
    }

    #[test]
    fn only_a_github_repository_is_an_address() {
        for address in [
            "",
            "http://github.com/owner/repo",
            "https://github.com.evil.test/owner/repo",
            "https://github.com@evil.test/owner/repo",
            "https://evil.test/owner/repo",
            "https://github.com/owner",
            "https://github.com/owner/",
            "https://github.com//repo",
            "https://github.com/owner/repo/",
            "https://github.com/owner/repo/issues",
            "https://github.com/owner/repo?x=1",
            "https://github.com/owner/repo#x",
            "https://github.com/owner/re po",
            "https://github.com/../repo",
            "https://github.com/owner/..",
            "https://github.com/owner/.",
        ] {
            assert_eq!(link_url(Some(address), LinkId::Source), None, "{address}");
        }
        assert!(REPOSITORY.is_none_or(|own| link_url(Some(own), LinkId::Source).is_some()));
    }

    #[test]
    fn a_browser_that_does_not_open_is_an_error() {
        let opener = MockOpener::default();
        opener.fail_with(PlatformError::Unavailable {
            operation: "open_url",
        });
        assert_eq!(
            open(Some(ADDRESS), LinkId::Source, &opener),
            Err(CommandError::new(ErrorCode::Unsupported))
        );
    }
}
