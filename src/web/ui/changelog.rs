//! Where a version's changelog is, as far as its package says.
//!
//! NuGet has no changelog field. What packages put in `<releaseNotes>` is
//! either the notes themselves or a link to them, and Chocolatey packages
//! mostly do the latter (a GitHub release, a `CHANGELOG.md`, a vendor's
//! "what's new" page). So a changelog is found when the release notes are a
//! link and nothing else, or when they name a link that reads like one. A
//! repository or project URL is not taken for one: for a Chocolatey package
//! that is often the packaging repository, not the software's.

/// Longer links are not offered: no changelog needs one, and the page would
/// carry it in full.
const MAX_URL: usize = 2048;

/// Words in a link that mark it as a changelog or release notes.
const HINTS: &[&str] = &[
    "changelog",
    "change-log",
    "change_log",
    "changes",
    "release",
    "news",
    "history",
    "whatsnew",
    "whats-new",
    "what-s-new",
];

/// The changelog link in `release_notes`, if there is one: the notes when
/// they are a single `http(s)` link, else the first link in them that reads
/// like a changelog.
pub(super) fn changelog_url(release_notes: Option<&str>) -> Option<&str> {
    let notes = release_notes?.trim();
    if !notes.contains(char::is_whitespace) {
        if let Some(url) = links(notes).next() {
            if url.len() == notes.len() {
                return Some(url);
            }
        }
    }
    links(notes).find(|url| {
        let lower = url.to_ascii_lowercase();
        HINTS.iter().any(|h| lower.contains(h))
    })
}

/// The `http(s)` links in `text`, each cut where Markdown, HTML or prose
/// would end it.
fn links(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = text;
    std::iter::from_fn(move || loop {
        let start = find_scheme(rest)?;
        let tail = &rest[start..];
        let end = tail
            .find(|c: char| {
                c.is_whitespace()
                    || c.is_control()
                    || matches!(
                        c,
                        '<' | '>' | '"' | '\'' | '`' | '(' | ')' | '[' | ']' | '{' | '}'
                    )
            })
            .unwrap_or(tail.len());
        let url = tail[..end].trim_end_matches(['.', ',', ';', ':', '!', '?', '*']);
        rest = &tail[end..];
        // A scheme with nothing after it is no link.
        let host = url.split_once("://").map_or("", |(_, h)| h);
        if !host.is_empty() && url.len() <= MAX_URL {
            return Some(url);
        }
    })
}

/// Where the next `http://` or `https://` starts, in any case.
fn find_scheme(text: &str) -> Option<usize> {
    let lower = text.to_ascii_lowercase();
    let http = lower.find("http://");
    let https = lower.find("https://");
    match (http, https) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

#[cfg(test)]
mod tests {
    use super::changelog_url;

    #[test]
    fn notes_that_are_a_link_are_the_changelog() {
        assert_eq!(
            changelog_url(Some("  https://github.com/o/r/releases/tag/v1.2.3\n")),
            Some("https://github.com/o/r/releases/tag/v1.2.3")
        );
        // Any link, even one without a hint: the notes point there.
        assert_eq!(
            changelog_url(Some("https://example.com/v/1.2")),
            Some("https://example.com/v/1.2")
        );
    }

    #[test]
    fn a_link_in_text_counts_when_it_reads_like_a_changelog() {
        let notes = "See the [Software Changelog](https://example.com/CHANGELOG.md).\n\
                     [Package Changelog](https://github.com/p/choco/commits)";
        assert_eq!(
            changelog_url(Some(notes)),
            Some("https://example.com/CHANGELOG.md")
        );
        assert_eq!(
            changelog_url(Some("Details: <https://example.com/Release-Notes/2.0>.")),
            Some("https://example.com/Release-Notes/2.0")
        );
        assert_eq!(
            changelog_url(Some("Fixed a bug, see HTTPS://Example.com/news.")),
            Some("HTTPS://Example.com/news")
        );
    }

    #[test]
    fn no_changelog_without_a_fitting_link() {
        assert_eq!(changelog_url(None), None);
        assert_eq!(changelog_url(Some("")), None);
        assert_eq!(changelog_url(Some("Fixed a crash on startup.")), None);
        assert_eq!(
            changelog_url(Some("Thanks to https://example.com/sponsor for the help.")),
            None
        );
        assert_eq!(changelog_url(Some("javascript:alert(1)")), None);
        assert_eq!(changelog_url(Some("https://")), None);
        let long = format!("https://example.com/changelog/{}", "a".repeat(3000));
        assert_eq!(changelog_url(Some(&long)), None);
    }

    /// The admin page links a pending version's changelog; the package page
    /// lists it with the other links; neither links one that is not `http(s)`.
    #[test]
    fn the_pages_link_the_changelog() {
        use crate::nuget::UrlBuilder;
        use crate::web::ui::fixtures::{feed_version, sample};
        use crate::web::ui::{admin_package_page, AdminPackageExtras};

        let urls = UrlBuilder::new("https://host");
        let admin = |notes: Option<&str>, pending: bool| {
            let mut p = sample();
            p.release_notes = notes.map(Into::into);
            admin_package_page(
                &urls,
                "Contoso.Utils",
                &[feed_version(p, pending, false)],
                &AdminPackageExtras::default(),
                "tok",
            )
        };
        let link = "href=\"https://example.com/CHANGELOG.md\"";
        let page = admin(Some("https://example.com/CHANGELOG.md"), true);
        assert!(page.contains(link), "{page}");
        assert!(page.contains(">Changelog</a>"));
        // A live version is past review; its row stays as it was.
        assert!(!admin(Some("https://example.com/CHANGELOG.md"), false).contains(link));
        assert!(!admin(Some("Fixed a crash."), true).contains(">Changelog</a>"));
        assert!(!admin(None, true).contains(">Changelog</a>"));

        let mut p = sample();
        p.release_notes = Some("See https://example.com/releases/1.0 for details".into());
        let links = crate::web::ui::package::render_links(&p);
        assert!(
            links.contains("https://example.com/releases/1.0"),
            "{links}"
        );
        assert!(links.contains(">Changelog</a>"));
    }
}
