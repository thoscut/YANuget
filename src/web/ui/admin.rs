//! The admin area's pages: the dashboard, a package's versions with their
//! actions, and the retention page.

use super::escape::{enc_path, escape_html};
use super::format::{group_digits, human_size, kv, kv_html, next_cleanup, plural, retention_rules};
use super::gallery::{pager, Paging};
use super::layout::{layout, Nav};
use crate::database::{AdminFilter, AdminOverview, PackageFile};
use crate::nuget::UrlBuilder;
use std::fmt::Write as _;

/// The form field (and header) carrying the admin CSRF token.
pub const CSRF_FIELD: &str = "_csrf";

/// The admin area's place in the header: current, and present.
const ADMIN_NAV: Nav<'static> = Nav {
    active: "admin",
    admin: true,
};

/// What the admin dashboard was asked to show: a filter and a page.
#[derive(Debug, Clone, Copy, Default)]
pub struct DashboardView<'a> {
    pub filter: AdminFilter,
    pub skip: i64,
    pub take: i64,
    /// The configured page size (`gallery_page_size`).
    pub default_take: i64,
    /// What a delete of a package's last version did, right after one.
    pub notice: Option<&'a ActionNotice>,
    /// The feed has another to copy and move versions to.
    pub moves: bool,
}

impl DashboardView<'_> {
    /// The dashboard's URL with `filter`, from `skip`, escaped for an
    /// attribute. The defaults are left out, so plain `/admin` stays the
    /// address of the first page of everything.
    fn href(&self, urls: &UrlBuilder, filter: AdminFilter, skip: i64) -> String {
        let mut query = Vec::new();
        if filter != AdminFilter::All {
            query.push(format!("filter={}", filter.as_str()));
        }
        if skip > 0 {
            query.push(format!("skip={skip}"));
        }
        if self.take != self.default_take.max(1) {
            query.push(format!("take={}", self.take));
        }
        let mut href = escape_html(&urls.app("/admin"));
        if !query.is_empty() {
            href.push('?');
            href.push_str(&query.join("&amp;"));
        }
        href
    }
}

/// The admin dashboard: the feed's packages, those waiting for approval
/// first, each linking to its management page, with a filter and a pager.
pub fn admin_dashboard_page(
    urls: &UrlBuilder,
    overview: &AdminOverview,
    view: &DashboardView,
) -> String {
    let view = DashboardView {
        skip: view.skip.max(0),
        take: view.take.max(1),
        ..*view
    };
    let retention = format!(
        "<a href=\"{}\">Retention: preview and clean up</a>",
        escape_html(&urls.app("/admin/retention"))
    );
    let bar = format!(
        "<div class=\"bar\"><h1 class=\"title\">Admin</h1>{retention}</div>{}",
        view.notice.map(ActionNotice::render).unwrap_or_default()
    );
    // What was just done comes first in the title, which a screen reader
    // reads out on load.
    let done = view
        .notice
        .map(|n| format!("{} \u{2014} ", n.short()))
        .unwrap_or_default();
    if overview.total == 0 {
        let body = format!("{bar}<p class=\"muted\">No packages published yet.</p>");
        return layout(
            urls,
            &format!("{done}Admin \u{2014} YANuget"),
            ADMIN_NAV,
            &body,
        );
    }

    // One click each, from the first page, as the gallery's orders are.
    let mut links = String::new();
    for (filter, label) in [
        (AdminFilter::All, "All"),
        (AdminFilter::Pending, "Pending"),
        (AdminFilter::Flagged, "Flagged"),
        (AdminFilter::Disabled, "Disabled"),
    ] {
        let current = if filter == view.filter {
            " aria-current=\"true\""
        } else {
            ""
        };
        let _ = write!(
            links,
            "<a href=\"{}\"{current}>{label} ({})</a>",
            view.href(urls, filter, 0),
            group_digits(overview.matching(filter)),
        );
    }
    let filters = format!(
        "<nav class=\"sort\" aria-label=\"Filter\">Show <span class=\"seg\">{links}</span></nav>"
    );

    let matching = overview.matching(view.filter);
    let list = if overview.packages.is_empty() {
        let (empty, back) = if matching > 0 {
            // Past the end: a bookmark, or a page an approval emptied.
            (
                "There is nothing on this page",
                format!(
                    "<a href=\"{}\">Back to the first page</a>",
                    view.href(urls, view.filter, 0)
                ),
            )
        } else {
            let empty = match view.filter {
                AdminFilter::Pending => "No version waits for approval",
                AdminFilter::Flagged => "No version is flagged",
                AdminFilter::Disabled => "No version is disabled",
                AdminFilter::All => "No packages",
            };
            (
                empty,
                format!(
                    "<a href=\"{}\">Show every package</a>",
                    view.href(urls, AdminFilter::All, 0)
                ),
            )
        };
        format!("<div class=\"empty\"><h2>{empty}</h2><p>{back}</p></div>")
    } else {
        let mut list = String::from("<ul class=\"rank\">");
        for p in &overview.packages {
            let mut badges = String::new();
            if p.pending > 0 {
                let _ = write!(
                    badges,
                    " <span class=\"badge pend\">{} pending</span>",
                    group_digits(p.pending)
                );
            }
            if p.flagged > 0 {
                let _ = write!(
                    badges,
                    " <span class=\"badge flag\" title=\"policy\">{} flagged</span>",
                    group_digits(p.flagged)
                );
            }
            // What clients cannot have and what retention keeps, so neither
            // drops out of sight once set.
            if p.disabled > 0 {
                let _ = write!(
                    badges,
                    " <span class=\"badge off\">{} disabled</span>",
                    group_digits(p.disabled)
                );
            }
            if p.pinned > 0 {
                let _ = write!(
                    badges,
                    " <span class=\"badge pin\">{} pinned</span>",
                    group_digits(p.pinned)
                );
            }
            if p.unlisted > 0 {
                let _ = write!(
                    badges,
                    " <span class=\"badge un\">{} unlisted</span>",
                    group_digits(p.unlisted)
                );
            }
            let _ = write!(
                list,
                "<li><span><a class=\"id\" href=\"{href}\">{id}</a>{badges}</span>\
                 <span class=\"muted\">{n} version{s}</span></li>",
                href = escape_html(&urls.app(&format!(
                    "/admin/packages/{}",
                    enc_path(&p.id.to_lowercase())
                ))),
                id = escape_html(&p.id),
                n = group_digits(p.versions),
                s = plural(p.versions),
            );
        }
        list.push_str("</ul>");
        list
    };

    let hidden = if view.filter == AdminFilter::All {
        String::new()
    } else {
        format!(
            "<input type=\"hidden\" name=\"filter\" value=\"{}\">",
            view.filter.as_str()
        )
    };
    let pager = pager(
        &Paging {
            action: escape_html(&urls.app("/admin")),
            href: &|skip| view.href(urls, view.filter, skip),
            hidden,
            skip: view.skip,
            take: view.take,
            default_take: view.default_take,
        },
        overview.packages.len() as i64,
        matching,
    );
    // `D3-8`: only the actions this feed offers: approving where a version
    // waits for it, copying and moving where there is another feed.
    let mut verbs = Vec::new();
    if overview.pending > 0 {
        verbs.push("approve");
    }
    verbs.extend(["disable", "pin", "delete"]);
    if view.moves {
        verbs.extend(["copy", "move"]);
    }
    let last = verbs.pop().unwrap_or_default();
    let body = format!(
        "{bar}<p class=\"muted\">Pick a package to {} or {last} its versions, or to list \
         unlisted ones again.</p>{filters}<div class=\"card\">{list}{pager}</div>",
        verbs.join(", ")
    );

    // A filter or a later page has a title of its own, as in the gallery.
    let pages = (matching + view.take - 1) / view.take;
    let current = view.skip / view.take + 1;
    let filtered = match view.filter {
        AdminFilter::All => String::new(),
        AdminFilter::Pending => ": pending".into(),
        AdminFilter::Flagged => ": flagged".into(),
        AdminFilter::Disabled => ": disabled".into(),
    };
    let title = if current > 1 && !overview.packages.is_empty() {
        format!("{done}Admin{filtered}, page {current} of {pages} \u{2014} YANuget")
    } else {
        format!("{done}Admin{filtered} \u{2014} YANuget")
    };
    layout(urls, &title, ADMIN_NAV, &body)
}

/// What the per-package admin page offers besides the versions themselves.
#[derive(Debug, Default, Clone, Copy)]
pub struct AdminPackageExtras<'a> {
    /// The next release ring, when this feed has one.
    pub promote_target: Option<&'a str>,
    /// The versions the promotion target already holds (normalized), each
    /// with whether it is still pending there.
    pub in_target: &'a [(String, bool)],
    /// What the last copy, move or promotion did, right after one.
    pub notice: Option<&'a TransferNotice>,
    /// What the last action on one version did, right after one.
    pub action: Option<&'a ActionNotice>,
    /// The other feeds this admin may copy or move versions into; with none,
    /// the page offers neither.
    pub transfer_targets: &'a [String],
    /// What the next retention cleanup would delete of this package.
    pub retention_plan: &'a [crate::retention::Pruned],
    /// Whether files can be attached (`[files].enabled`).
    pub files_enabled: bool,
    /// The files attached to any of the versions.
    pub files: &'a [PackageFile],
    /// The internalizer reports of pending versions that carry one.
    pub reports: &'a [VersionReport],
}

/// A pending version's internalizer report, as far as it could be read.
#[derive(Debug)]
pub struct VersionReport {
    /// The normalized version.
    pub version: String,
    pub view: ReportView,
}

#[derive(Debug)]
pub enum ReportView {
    Read {
        report: Box<crate::report::Report>,
        /// The prelude's text, or why it could not be read; `None` when the
        /// report names none.
        prelude: Option<Result<String, String>>,
    },
    /// The package has a report, and this is why it could not be read.
    Unreadable(String),
}

impl VersionReport {
    /// What stands in the way of approving the version: files the report
    /// says are attached but are not (or differ), a prelude it names but the
    /// package lacks, a report that cannot be read. An interrupted or
    /// half-repeated run looks like this, and its install would fail.
    pub fn problems(&self, attached: &[PackageFile]) -> Vec<String> {
        let (report, prelude) = match &self.view {
            ReportView::Unreadable(e) => return vec![format!("the report cannot be read: {e}")],
            ReportView::Read { report, prelude } => (report, prelude),
        };
        let mut problems = Vec::new();
        if let Some(Err(e)) = prelude {
            problems.push(format!("the prelude cannot be read: {e}"));
        }
        let ours = |name: &str| {
            attached
                .iter()
                .find(|f| f.normalized_version == self.version && f.name.eq_ignore_ascii_case(name))
        };
        for d in &report.downloads {
            let Some(name) = d.file.as_deref() else {
                continue;
            };
            match ours(name) {
                None => problems.push(format!("{name} is not attached")),
                Some(f) => {
                    let sha_differs = d
                        .sha256
                        .as_deref()
                        .is_some_and(|h| !h.eq_ignore_ascii_case(&f.sha256));
                    let size_differs = d.size.is_some_and(|s| s != f.size);
                    if sha_differs || size_differs {
                        problems.push(format!(
                            "the attached {name} is not the file the report describes"
                        ));
                    }
                }
            }
        }
        problems
    }
}

/// Which cross-feed action a [`TransferNotice`] reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferOp {
    Promote,
    Copy,
    Move,
}

impl TransferOp {
    /// The query value that names this action.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Promote => "promote",
            Self::Copy => "copy",
            Self::Move => "move",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "promote" => Self::Promote,
            "copy" => Self::Copy,
            "move" => Self::Move,
            _ => return None,
        })
    }
}

/// What a copy, move or promotion into another feed did, shown at the top of
/// the package page afterwards.
#[derive(Debug, Clone)]
pub struct TransferNotice {
    pub op: TransferOp,
    /// The feed the versions went to.
    pub target: String,
    /// That feed's admin page for the package, where pending versions are
    /// approved.
    pub target_admin: String,
    /// The version, for a single promotion.
    pub version: Option<String>,
    /// Added and live there (as live as they are here).
    pub added: usize,
    /// Added, but waiting for approval there.
    pub pending: usize,
    /// Already there; left as they were.
    pub present: usize,
}

impl TransferNotice {
    fn render(&self, id: &str) -> String {
        let target = escape_html(&self.target);
        let approve = format!(
            "<a href=\"{}\">approve {} in {target}</a>",
            escape_html(&self.target_admin),
            if self.pending == 1 { "it" } else { "them" },
        );
        let (text, warn) = match (&self.version, self.op) {
            (Some(v), TransferOp::Promote) => {
                let what = format!("{} {}", escape_html(id), escape_html(v));
                if self.present > 0 {
                    (
                        format!("{target} already holds {what}, so nothing changed there."),
                        true,
                    )
                } else if self.pending > 0 {
                    (
                        format!(
                            "Promoted {what} to {target}. It is pending there and clients \
                             cannot see it until you {approve}."
                        ),
                        false,
                    )
                } else {
                    (format!("Promoted {what} to {target}."), false)
                }
            }
            _ => {
                let total = self.added + self.pending + self.present;
                let verb = match self.op {
                    TransferOp::Promote => "Promoted",
                    TransferOp::Copy => "Copied",
                    TransferOp::Move => "Moved",
                };
                let mut text = format!(
                    "{verb} {total} version{} to {target}.",
                    plural(total as i64)
                );
                if self.present > 0 {
                    let _ = write!(
                        text,
                        " {} {} already there and kept {} state there.",
                        self.present,
                        if self.present == 1 { "was" } else { "were" },
                        if self.present == 1 { "its" } else { "their" },
                    );
                }
                if self.pending > 0 {
                    let _ = write!(
                        text,
                        " {} {} pending there; clients cannot see {} until you {approve}.",
                        self.pending,
                        if self.pending == 1 { "is" } else { "are" },
                        if self.pending == 1 { "it" } else { "them" },
                    );
                }
                (text, false)
            }
        };
        done_notice(warn, &text)
    }

    /// The notice in a few words, for the page title.
    fn short(&self) -> String {
        let verb = match self.op {
            TransferOp::Promote => "Promoted",
            TransferOp::Copy => "Copied",
            TransferOp::Move => "Moved",
        };
        match &self.version {
            Some(v) => format!("{verb} {v} to {}", self.target),
            None => format!("{verb} to {}", self.target),
        }
    }
}

/// The notice after an action, at the top of the page the action leads back
/// to. A live region announces only what changes after the page has loaded,
/// and this one is there from the start; so the redirect ends in `#done` and
/// the page script moves the focus here, which has a screen reader read it
/// out. The page title starts with the notice's short form as well.
pub(super) fn done_notice(warn: bool, text: &str) -> String {
    format!(
        "<p id=\"done\" class=\"notice{}\" role=\"status\" tabindex=\"-1\">{text}</p>",
        if warn { " warn" } else { "" }
    )
}

/// An action on one version from a row of the admin page (or `yanuget
/// admin`), as the notice after it names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VersionOp {
    Approve,
    Enable,
    Disable,
    Pin,
    Unpin,
    Relist,
    Delete,
    /// An attached file was removed from the version.
    Detach,
}

impl VersionOp {
    /// The query value that names this action: its route's last segment.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Approve => "approve",
            Self::Enable => "enable",
            Self::Disable => "disable",
            Self::Pin => "pin",
            Self::Unpin => "unpin",
            Self::Relist => "relist",
            Self::Delete => "delete",
            Self::Detach => "detach",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "approve" => Self::Approve,
            "enable" => Self::Enable,
            "disable" => Self::Disable,
            "pin" => Self::Pin,
            "unpin" => Self::Unpin,
            "relist" => Self::Relist,
            "delete" => Self::Delete,
            "detach" => Self::Detach,
            _ => return None,
        })
    }

    /// The state the action leaves a version in, as in "was already …".
    fn past(self) -> &'static str {
        match self {
            Self::Approve => "approved",
            Self::Enable => "enabled",
            Self::Disable => "disabled",
            Self::Pin => "pinned",
            Self::Unpin => "unpinned",
            Self::Relist => "listed",
            Self::Delete => "deleted",
            Self::Detach => "deleted",
        }
    }

    /// The past tense that starts a notice: "Pinned …".
    fn verb(self) -> &'static str {
        match self {
            Self::Approve => "Approved",
            Self::Enable => "Enabled",
            Self::Disable => "Disabled",
            Self::Pin => "Pinned",
            Self::Unpin => "Unpinned",
            Self::Relist => "Listed",
            Self::Delete => "Deleted",
            // One verb for a file, as on its button and in the docs (`D3-6`).
            Self::Detach => "Deleted",
        }
    }
}

/// How many versions a notice after a selection names before it counts the
/// rest.
const MAX_NOTICE_VERSIONS: usize = 10;

/// What an action on one or more versions did, shown at the top of the page
/// the action leads back to: the package's, or the dashboard after the last
/// version went. Without it a click on Disable came back to the same page
/// with only a badge changed somewhere in the table, and a delete to a list
/// one row shorter.
#[derive(Debug, Clone)]
pub struct ActionNotice {
    pub op: VersionOp,
    /// The id, as published.
    pub id: String,
    /// The normalized versions: one from a row, any number from the
    /// selection form. Never empty.
    pub versions: Vec<String>,
    /// The version already was what the action makes it: nothing changed.
    pub unchanged: bool,
    /// After a selection, the versions among [`Self::versions`] that already
    /// were what the action makes them, when the others changed (`D3-3`).
    pub already: Vec<String>,
    /// The file removed, for [`VersionOp::Detach`].
    pub file: Option<String>,
}

impl ActionNotice {
    /// The versions the action changed: all but [`Self::already`].
    fn changed(&self) -> Vec<&String> {
        self.versions
            .iter()
            .filter(|v| !self.already.contains(v))
            .collect()
    }

    pub fn render(&self) -> String {
        let id = escape_html(&self.id);
        let list = |versions: &[&String]| {
            let mut list = versions
                .iter()
                .take(MAX_NOTICE_VERSIONS)
                .map(|v| escape_html(v))
                .collect::<Vec<_>>()
                .join(", ");
            if versions.len() > MAX_NOTICE_VERSIONS {
                let _ = write!(list, " and {} more", versions.len() - MAX_NOTICE_VERSIONS);
            }
            list
        };
        let n = self.versions.len();
        let changed = if self.unchanged {
            self.versions.iter().collect()
        } else {
            self.changed()
        };
        let k = changed.len();
        let (what, it, shows) = if !self.already.is_empty() && !self.unchanged {
            // Some of a selection: "Pinned 1 of 2 versions of X (2.8.0)".
            (
                format!("{k} of {n} versions of {id} ({})", list(&changed)),
                if k == 1 { "it" } else { "them" },
                if k == 1 { "it shows" } else { "they show" },
            )
        } else if n == 1 {
            (
                format!("{id} {}", escape_html(&self.versions[0])),
                "it",
                "it shows",
            )
        } else {
            (
                format!("{n} versions of {id} ({})", list(&changed)),
                "them",
                "they show",
            )
        };
        let text = if self.unchanged {
            let was = if n == 1 { "was" } else { "were" };
            format!("{what} {was} already {}; nothing changed.", self.op.past())
        } else {
            let verb = self.op.verb();
            match self.op {
                VersionOp::Approve => format!("{verb} {what}: clients can see {it} now."),
                VersionOp::Enable => format!("{verb} {what}: clients can download {it} again."),
                VersionOp::Disable => {
                    format!("{verb} {what}: clients can no longer see or download {it}.")
                }
                VersionOp::Pin => format!("{verb} {what}: retention never deletes {it}."),
                VersionOp::Unpin => format!("{verb} {what}: retention may delete {it} again."),
                VersionOp::Relist => {
                    format!("{verb} {what} again: {shows} in search and version lists.")
                }
                VersionOp::Delete => format!("{verb} {what} from this feed."),
                VersionOp::Detach => format!(
                    "{verb} the file {} from {what}.",
                    escape_html(self.file.as_deref().unwrap_or_default())
                ),
            }
        };
        let mut text = text;
        if !self.unchanged && !self.already.is_empty() {
            let already: Vec<&String> = self.already.iter().collect();
            let was = if already.len() == 1 { "was" } else { "were" };
            let _ = write!(
                text,
                " {} {was} already {}.",
                list(&already),
                self.op.past()
            );
        }
        done_notice(false, &text)
    }

    /// The notice in a few words, for the page title: "Disabled 1.0.5".
    pub fn short(&self) -> String {
        if self.unchanged {
            return "Nothing changed".to_string();
        }
        let verb = self.op.verb();
        let changed = self.changed();
        let what = match (self.op, &self.file, changed.as_slice()) {
            (VersionOp::Detach, Some(file), _) => file.clone(),
            (_, _, [one]) => (*one).clone(),
            (_, _, many) => format!("{} versions", many.len()),
        };
        let again = if self.op == VersionOp::Relist {
            " again"
        } else {
            ""
        };
        format!("{verb} {what}{again}")
    }
}

/// The per-package admin page: every version (incl. disabled, pending and
/// flagged) with moderation actions.
///
/// Each row has its own buttons for the common one-version case. Below the
/// table, one form acts on every ticked version at once — which is also how a
/// whole package is disabled, deleted or moved: tick them all. The boxes sit
/// in the table but belong to that form through their `form` attribute,
/// because a form cannot wrap the rows' own forms.
pub fn admin_package_page(
    urls: &UrlBuilder,
    id: &str,
    versions: &[crate::database::FeedVersion],
    extras: &AdminPackageExtras,
    csrf_token: &str,
) -> String {
    let mut ordered: Vec<&crate::database::FeedVersion> = versions.iter().collect();
    ordered.sort_by(|a, b| b.package.version.cmp(&a.package.version));

    let lower = id.to_lowercase();
    let action = |v: &str, op: &str| {
        escape_html(&urls.app(&format!(
            "/admin/packages/{}/{}/{}",
            enc_path(&lower),
            enc_path(v),
            op
        )))
    };
    // Every admin form carries the CSRF token; the handlers reject a POST
    // without it, so a cross-site form submission cannot ride the browser's
    // auto-replayed Basic credentials.
    let csrf = format!(
        "<input type=\"hidden\" name=\"{CSRF_FIELD}\" value=\"{}\">",
        escape_html(csrf_token)
    );
    // Every row has the same buttons, so each carries its version, unseen,
    // in its name: a screen reader's list of buttons (or "click Delete" to
    // voice control) otherwise offers seven alike. The visible label stays
    // the start of the name.
    let button = |v: &str, op: &str, label: &str| {
        format!(
            "<form method=\"post\" action=\"{}\">{csrf}<button type=\"submit\">{label}\
             <span class=\"vh\"> {}</span></button></form>",
            action(v, op),
            escape_html(v),
        )
    };

    let mut rows = String::new();
    for fv in &ordered {
        let p = &fv.package;
        let v = p.normalized_version();
        let dv = escape_html(&v);
        let mut status = if fv.pending {
            "<span class=\"badge pend\">pending</span>".to_string()
        } else if !p.enabled {
            "<span class=\"badge off\">disabled</span>".to_string()
        } else if p.listed {
            "<span class=\"badge ok\">active</span>".to_string()
        } else {
            "<span class=\"badge un\">unlisted</span>".to_string()
        };
        if fv.flagged {
            status.push_str(" <span class=\"badge flag\" title=\"policy\">flagged</span>");
        }
        if fv.pinned {
            status.push_str(" <span class=\"badge pin\">pinned</span>");
        }

        let mut actions = String::new();
        let report = extras.reports.iter().find(|r| r.version == v);
        let problems = report.map(|r| r.problems(extras.files)).unwrap_or_default();
        if fv.pending {
            // The build this page shows, so approving it cannot approve one
            // pushed after the page was loaded.
            let mut build = format!(
                "<input type=\"hidden\" name=\"build\" value=\"{}\">",
                escape_html(&format!("{v}:{}", p.package_hash))
            );
            // And its files, which the package hash does not cover.
            if extras.files_enabled {
                let shown = extras.files.iter().filter(|f| f.normalized_version == v);
                let _ = write!(
                    build,
                    "<input type=\"hidden\" name=\"files\" value=\"{}\">",
                    escape_html(&format!(
                        "{v}:{}",
                        crate::database::files_fingerprint(shown)
                    ))
                );
            }
            // The same fields for the selection form; no value holds a quote.
            actions.push_str(&build.replace("\">", "\" form=\"bulk\">"));
            if problems.is_empty() {
                let _ = write!(
                    actions,
                    "<form method=\"post\" action=\"{}\">{csrf}{build}\
                     <button type=\"submit\">Approve<span class=\"vh\"> {dv}</span></button></form>",
                    action(&v, "approve")
                );
            } else {
                // Not refused: the reviewer may know better (a file attached
                // under another name, a report from an older run). Asked.
                let _ = write!(
                    actions,
                    "<form method=\"post\" action=\"{a}\" data-confirm=\"{confirm}\">{csrf}{build}\
                     <button type=\"submit\">Approve<span class=\"vh\"> {dv}</span></button></form>",
                    a = action(&v, "approve"),
                    confirm = escape_html(&format!(
                        "The internalizer report of {id} {v} does not match the package: {}. \
                         Approve it anyway?",
                        problems.join("; ")
                    )),
                );
            }
        }
        if let Some(target) = extras.promote_target {
            // Promoting what the target already holds changes nothing there,
            // so the row says where it is instead of offering the button.
            match extras.in_target.iter().find(|(tv, _)| *tv == v) {
                Some((_, true)) => {
                    let _ = write!(
                        status,
                        " <span class=\"badge pend\">pending in {}</span>",
                        escape_html(target)
                    );
                }
                Some((_, false)) => {
                    let _ = write!(
                        status,
                        " <span class=\"badge ok\">in {}</span>",
                        escape_html(target)
                    );
                }
                None => actions.push_str(&button(
                    &v,
                    "promote",
                    &format!("Promote \u{2192} {}", escape_html(target)),
                )),
            }
        }
        // Enable/disable and pin/unpin toggle with the current state.
        if p.enabled {
            actions.push_str(&button(&v, "disable", "Disable"));
        } else {
            actions.push_str(&button(&v, "enable", "Enable"));
        }
        // An unlisted version (a client's `nuget delete`) comes back here,
        // rather than only through the push key's raw relist request.
        if !p.listed {
            actions.push_str(&button(&v, "relist", "List again"));
        }
        if fv.pinned {
            actions.push_str(&button(&v, "unpin", "Unpin"));
        } else {
            actions.push_str(&button(&v, "pin", "Pin"));
        }
        // Download sits after the state actions, so that its absence on a
        // withheld version does not shift them, and Delete stays last.
        // Only what clients could fetch too: a disabled or pending version is
        // withheld by the download endpoint, and a link to a 404 helps nobody.
        if p.enabled && !fv.pending {
            let _ = write!(
                actions,
                "<a class=\"btn\" href=\"{}\" aria-label=\"Download {dv}\">Download</a>",
                escape_html(&urls.package_download(&lower, &v)),
            );
        }
        // A pin keeps a version from retention, not from an admin: say so
        // before deleting one.
        let confirm = if fv.pinned {
            format!(
                "{id} {v} is pinned, which only keeps it from retention. Remove it from this \
                 feed anyway? If no other feed uses it, the files are deleted."
            )
        } else {
            format!(
                "Remove {id} {v} from this feed? If no other feed uses it, the files are deleted."
            )
        };
        let _ = write!(
            actions,
            "<form class=\"del\" method=\"post\" action=\"{a}\" data-confirm=\"{confirm}\">{csrf}\
             <button type=\"submit\" class=\"danger\">Delete<span class=\"vh\"> {dv}</span></button></form>",
            a = action(&v, "delete"),
            confirm = escape_html(&confirm),
        );

        let mut notes = match (fv.flagged, fv.flag_reason.as_deref()) {
            (true, Some(r)) => format!("<div class=\"meta\">{}</div>", escape_html(r)),
            _ => String::new(),
        };
        if let Some(r) = report {
            let what = if problems.is_empty() {
                "Internalized; the report is below.".to_string()
            } else {
                format!("Do not approve yet: {}.", problems.join("; "))
            };
            let _ = write!(
                notes,
                "<div class=\"meta{cls}\"><a href=\"#report-{anchor}\">{what}</a></div>",
                cls = if problems.is_empty() { "" } else { " doomed" },
                anchor = escape_html(&r.version),
                what = escape_html(&what),
            );
        }
        // What changed in a version waiting for review, where the package
        // links to it.
        if fv.pending || report.is_some() {
            if let Some(url) = super::changelog::changelog_url(p.release_notes.as_deref())
                .and_then(super::escape::safe_href)
            {
                let _ = write!(
                    notes,
                    "<div class=\"meta\"><a href=\"{}\" rel=\"nofollow noopener noreferrer\" \
                     aria-label=\"Changelog of {dv}\">Changelog</a></div>",
                    escape_html(url),
                );
            }
        }
        if let Some(planned) = extras
            .retention_plan
            .iter()
            .find(|planned| planned.version == p.version)
        {
            let _ = write!(
                notes,
                "<div class=\"meta doomed\">The next cleanup deletes this: {}.</div>",
                escape_html(&planned.reason.describe())
            );
        }
        let _ = write!(
            rows,
            "<tr{off}><td class=\"pick\"><input type=\"checkbox\" name=\"v\" value=\"{dv}\" \
             form=\"bulk\" aria-label=\"Select {dv}\"></td>\
             <td>{pre}<span class=\"nw\">{dv}</span>{notes}</td><td>{status}</td>\
             <td class=\"muted\">{dl}<span class=\"unit\"> download{dls}</span></td>\
             <td><div class=\"actions\">{actions}</div></td></tr>",
            pre = if p.is_prerelease() {
                "<span class=\"badge pre\">prerelease</span> "
            } else {
                ""
            },
            dl = group_digits(p.downloads as i64),
            dls = plural(p.downloads as i64),
            off = if p.enabled { "" } else { " class=\"off\"" },
        );
    }

    // The selection form. "Enable" comes first on purpose: pressing Enter in a
    // form submits it with its first button, and that must never be Delete.
    // The selection's Approve asks, as each row's does, when a pending
    // version's internalizer report does not match its package.
    let mismatched: Vec<String> = ordered
        .iter()
        .filter(|fv| fv.pending)
        .map(|fv| fv.package.normalized_version())
        .filter(|v| {
            extras
                .reports
                .iter()
                .find(|r| r.version == *v)
                .is_some_and(|r| !r.problems(extras.files).is_empty())
        })
        .collect();
    let approve = if !ordered.iter().any(|fv| fv.pending) {
        String::new()
    } else if mismatched.is_empty() {
        "<button type=\"submit\" name=\"op\" value=\"approve\">Approve</button>".to_string()
    } else {
        format!(
            "<button type=\"submit\" name=\"op\" value=\"approve\" \
             data-confirm=\"{}\">Approve</button>",
            escape_html(&format!(
                "The internalizer report does not match the package for {id} {}. Approve \
                 the selection anyway?",
                mismatched.join(", ")
            ))
        )
    };
    let transfer = if extras.transfer_targets.is_empty() {
        String::new()
    } else {
        let options: String = extras
            .transfer_targets
            .iter()
            .map(|t| format!("<option value=\"{t}\">{t}</option>", t = escape_html(t)))
            .collect();
        format!(
            "<span class=\"to\"><label for=\"bulk-target\">Feed</label>\
             <select id=\"bulk-target\" name=\"target\">{options}</select>\
             <button type=\"submit\" name=\"op\" value=\"copy\">Copy to feed</button>\
             <button type=\"submit\" name=\"op\" value=\"move\">Move to feed</button></span>"
        )
    };
    let bulk = format!(
        "<form id=\"bulk\" class=\"bulk\" method=\"post\" action=\"{act}\" \
         aria-labelledby=\"bulk-l\">{csrf}\
         <span id=\"bulk-l\"><b>With the selected versions</b></span>\
         <button type=\"submit\" name=\"op\" value=\"enable\">Enable</button>\
         <button type=\"submit\" name=\"op\" value=\"relist\">List again</button>\
         <button type=\"submit\" name=\"op\" value=\"disable\">Disable</button>{approve}\
         <button type=\"submit\" name=\"op\" value=\"pin\">Pin</button>\
         <button type=\"submit\" name=\"op\" value=\"unpin\">Unpin</button>{transfer}\
         <button type=\"submit\" name=\"op\" value=\"delete\" class=\"danger\" \
         data-confirm=\"{confirm}\">Delete</button>\
         <span id=\"bulk-note\" role=\"status\"></span></form>",
        act = escape_html(&urls.app(&format!("/admin/packages/{}", enc_path(&lower)))),
        confirm = escape_html(&format!(
            "Remove the selected versions of {id} from this feed, pinned or not? \
             Versions no other feed holds are deleted for good."
        )),
    );

    let body = format!(
        "<nav class=\"crumbs\" aria-label=\"Breadcrumb\">\
         <a href=\"{admin}\">Admin</a> <span aria-hidden=\"true\">/</span> <span>{eid_breaks}</span></nav>\
         <div class=\"bar\"><h1 class=\"title\">{eid_breaks}</h1>\
         <a href=\"{gallery}\">Open in the gallery</a></div>{notice}\
         <p class=\"muted\">Disabled and pending versions are hidden from clients and not \
         downloadable. Unlisted versions (what a client's <code>nuget delete</code> leaves) \
         still restore by exact version; List again shows them in search. A pinned version is \
         never deleted by retention. Delete removes the version from this feed; its files go \
         only when no other feed holds it.</p>\
         <div class=\"card\"><div class=\"scroll\"><table class=\"atbl vers\">\
         <thead><tr><th class=\"pick\"><input type=\"checkbox\" class=\"all\" \
         aria-label=\"Select every version\" hidden></th>\
         <th>Version</th><th>Status</th><th>Downloads</th><th>Actions</th></tr></thead>\
         <tbody>{rows}</tbody></table></div>{bulk}</div>{reports}{files}",
        admin = escape_html(&urls.app("/admin")),
        gallery = escape_html(&urls.app(&format!("/packages/{}", enc_path(&lower)))),
        eid_breaks = escape_html(id).replace('.', ".<wbr>"),
        notice = extras
            .notice
            .map(|n| n.render(id))
            .or_else(|| extras.action.map(ActionNotice::render))
            .unwrap_or_default(),
        reports = admin_reports(id, extras),
        files = admin_files(urls, id, extras, &csrf),
    );
    // What was just done comes first in the title, which a screen reader
    // reads out on load.
    let done = extras
        .notice
        .map(TransferNotice::short)
        .or_else(|| extras.action.map(ActionNotice::short))
        .map(|short| format!("{short} \u{2014} "))
        .unwrap_or_default();
    layout(
        urls,
        &format!("{done}Admin \u{2014} {id}"),
        ADMIN_NAV,
        &body,
    )
}

/// The internalizer reports of the pending versions: where the package came
/// from, each original URL with the file that replaces it, whether a checksum
/// vouched for it, the warnings and the prelude. Every value is the report's,
/// which is the package's, so all of it is escaped, no URL is a link, and the
/// characters that hide or reorder text are written out
/// ([`crate::report::Report::revealed`]).
fn admin_reports(id: &str, extras: &AdminPackageExtras) -> String {
    let mut out = String::new();
    for vr in extras.reports {
        let v = escape_html(&vr.version);
        let problems = vr.problems(extras.files);
        let warn = if problems.is_empty() {
            String::new()
        } else {
            let items: String = problems
                .iter()
                .map(|p| format!("<li>{}</li>", escape_html(&yanuget_pkg::text::reveal(p))))
                .collect();
            format!(
                "<div class=\"notice warn\" role=\"status\">This version does not match its \
                 report, so its install would fail. A run that was interrupted leaves it like \
                 this; run it again, or attach the files, before approving.<ul>{items}</ul></div>"
            )
        };
        let body = match &vr.view {
            ReportView::Unreadable(_) => String::new(),
            ReportView::Read { report, prelude } => {
                let prelude = prelude.as_ref().map(|p| {
                    p.clone()
                        .map(|t| yanuget_pkg::text::reveal(&t).into_owned())
                });
                report_body(
                    id,
                    &vr.version,
                    &report.revealed(),
                    prelude.as_ref(),
                    extras.files,
                )
            }
        };
        let _ = write!(
            out,
            "<div class=\"card\" id=\"report-{v}\"><h2>Internalizer report: {v}</h2>{warn}{body}</div>"
        );
    }
    out
}

fn report_body(
    id: &str,
    version: &str,
    report: &crate::report::Report,
    prelude: Option<&Result<String, String>>,
    attached: &[PackageFile],
) -> String {
    use crate::report::ChecksumStatus;
    let mut rows = String::new();
    rows.push_str(&kv("Status", report.status.as_str()));
    for reason in &report.reasons {
        rows.push_str(&kv("Reason", reason));
    }
    if !report.package.id.eq_ignore_ascii_case(id)
        || crate::version::NuGetVersion::parse(&report.package.version)
            .map(|rv| rv.normalized() != version)
            .unwrap_or(true)
    {
        rows.push_str(&kv_html(
            "Written for",
            &format!(
                "<span class=\"doomed\">{} {}, not this version</span>",
                escape_html(&report.package.id),
                escape_html(&report.package.version)
            ),
        ));
    }
    rows.push_str(&kv_html(
        "Upstream",
        &format!("<code>{}</code>", escape_html(&report.upstream.source)),
    ));
    if let Some(sha) = &report.upstream.sha512 {
        rows.push_str(&kv_html(
            "Upstream SHA-512",
            &format!("<code>{}</code>", escape_html(sha)),
        ));
    }
    if let Some(env) = &report.environment {
        for (label, value) in [
            ("Chocolatey", &env.chocolatey_version),
            ("Image SHA-256", &env.image_sha256),
            ("Internalizer", &env.tool_version),
        ] {
            if let Some(value) = value {
                rows.push_str(&kv_html(
                    label,
                    &format!("<code>{}</code>", escape_html(value)),
                ));
            }
        }
    }
    if let Some(at) = &report.generated_at {
        rows.push_str(&kv("Written", at));
    }
    let mut out = format!("<div class=\"kv\">{rows}</div>");

    if !report.downloads.is_empty() {
        let mut rows = String::new();
        for d in &report.downloads {
            let file = match d.file.as_deref() {
                None => "<span class=\"muted\">not attached</span>".to_string(),
                Some(name) => {
                    let here = attached.iter().any(|f| {
                        f.normalized_version == version && f.name.eq_ignore_ascii_case(name)
                    });
                    if here {
                        escape_html(name)
                    } else {
                        format!(
                            "<span class=\"doomed\">{} (missing)</span>",
                            escape_html(name)
                        )
                    }
                }
            };
            let checksum = match (d.checksum.status, d.checksum.algorithm.as_deref()) {
                (ChecksumStatus::Verified, Some(alg)) => {
                    format!("<span class=\"badge ok\">verified</span> {}", escape_html(alg))
                }
                (ChecksumStatus::Verified, None) => "<span class=\"badge ok\">verified</span>".into(),
                (ChecksumStatus::TrustOnFirstUse, alg) => format!(
                    "<span class=\"badge pre\" title=\"No checksum, or only MD5 or SHA-1: what the URL \
                     served on the day of the capture is what was pinned\">trust on first use</span>{}",
                    alg.map(|a| format!(" {}", escape_html(a))).unwrap_or_default()
                ),
                (ChecksumStatus::Unknown, _) => "<span class=\"badge\">unknown</span>".into(),
            };
            let _ = write!(
                rows,
                "<tr><td><code>{url}</code>{helper}</td><td>{file}</td><td class=\"muted\">{size}</td>\
                 <td>{checksum}</td></tr>",
                url = escape_html(&d.url),
                helper = d
                    .helper
                    .as_deref()
                    .map(|h| format!("<div class=\"meta\">{}</div>", escape_html(h)))
                    .unwrap_or_default(),
                size = d.size.map(human_size).unwrap_or_default(),
            );
        }
        let _ = write!(
            out,
            "<h3>Downloads</h3><div class=\"scroll\"><table class=\"atbl\"><thead><tr>\
             <th>Original URL</th><th>File</th><th>Size</th><th>Checksum</th></tr></thead>\
             <tbody>{rows}</tbody></table></div>"
        );
    }
    if !report.warnings.is_empty() {
        let items: String = report
            .warnings
            .iter()
            .map(|w| format!("<li>{}</li>", escape_html(w)))
            .collect();
        let _ = write!(out, "<h3>Warnings</h3><ul>{items}</ul>");
    }
    // A person's overrides change what the package installs, so the reviewer
    // sees them next to the warnings.
    if !report.overrides.is_empty() {
        let items: String = report
            .overrides
            .iter()
            .map(|o| format!("<li>{}</li>", escape_html(o)))
            .collect();
        let _ = write!(out, "<h3>Overrides</h3><ul>{items}</ul>");
    }
    if let (Some(entry), Some(Ok(text))) = (report.prelude.as_deref(), prelude) {
        let _ = write!(
            out,
            "<details><summary>Prelude <code>{}</code></summary><pre>{}</pre></details>",
            escape_html(entry),
            escape_html(text)
        );
    }
    out
}

/// The admin page's list of a package's attached files, each downloadable and
/// deletable, and how to attach more.
fn admin_files(urls: &UrlBuilder, id: &str, extras: &AdminPackageExtras, csrf: &str) -> String {
    if !extras.files_enabled {
        return String::new();
    }
    let how = format!(
        "<p class=\"muted\">Attach a file with <code>PUT {put}</code> and the push key, resumably \
         with tus at <code>{tus}</code>, or over SSH through the inbox; \
         <a href=\"{docs}\">the documentation</a> has the details.</p>",
        put = escape_html(&urls.app("/api/v2/files/{id}/{version}/{name}")),
        tus = escape_html(&urls.app("/api/v2/uploads")),
        docs = escape_html(&urls.app("/docs/api/#attached-files")),
    );
    if extras.files.is_empty() {
        return format!("<div class=\"card\"><h2>Files</h2><p>No files attached.</p>{how}</div>");
    }
    let mut rows = String::new();
    for f in extras.files {
        let action = escape_html(&urls.app(&format!(
            "/admin/packages/{}/{}/files/{}/delete",
            enc_path(&f.lower_id),
            enc_path(&f.normalized_version),
            enc_path(&f.name)
        )));
        let _ = write!(
            rows,
            "<tr><td><span class=\"nw\">{v}</span></td><td>{name}</td><td class=\"muted\">{size}</td>\
             <td><code title=\"{sha}\">{short}\u{2026}</code></td><td class=\"muted\">{dl}</td>\
             <td><div class=\"actions\"><a class=\"btn\" href=\"{href}\" aria-label=\"Download {name}\">Download</a>\
             <form method=\"post\" action=\"{action}\" data-confirm=\"{confirm}\">{csrf}\
             <button type=\"submit\" class=\"danger\">Delete<span class=\"vh\"> {name}</span></button>\
             </form></div></td></tr>",
            v = escape_html(&f.normalized_version),
            name = escape_html(&f.name),
            size = human_size(f.size),
            sha = escape_html(&f.sha256),
            short = escape_html(&f.sha256[..f.sha256.len().min(12)]),
            dl = group_digits(f.downloads as i64),
            href = escape_html(&urls.file_download(&f.lower_id, &f.normalized_version, &f.name)),
            confirm = escape_html(&format!(
                "Delete {} from {id} {}? Install scripts that fetch it will fail.",
                f.name, f.normalized_version
            )),
        );
    }
    format!(
        "<div class=\"card\"><h2>Files</h2><div class=\"scroll\"><table class=\"atbl files\">\
         <thead><tr><th>Version</th><th>File</th><th>Size</th><th>SHA-256</th><th>Downloads</th>\
         <th>Actions</th></tr></thead><tbody>{rows}</tbody></table></div>{how}</div>"
    )
}

/// What the retention page says after a cleanup it was asked for.
#[derive(Debug, Clone, Copy)]
pub enum RetentionNotice {
    None,
    /// A cleanup ran and did this.
    Done(crate::retention::Outcome),
    /// The plan changed between looking and clicking; nothing was deleted.
    Changed,
    /// A cleanup was already running; nothing was deleted.
    Busy,
}

/// Everything the retention page shows.
pub struct RetentionView<'a> {
    pub rules: &'a crate::config::RetentionConfig,
    pub last: Option<crate::retention::Report>,
    pub running: bool,
    /// When the scheduled sweep runs next, when there is one.
    pub next_run: Option<jiff::Timestamp>,
    /// The time the page is rendered at, for "in 14 min".
    pub now: jiff::Timestamp,
    /// The next cleanup's plan, when there are rules to plan with.
    pub preview: Option<&'a crate::retention::Preview>,
    pub csrf_token: &'a str,
    pub notice: RetentionNotice,
}

/// How many planned deletions the retention page lists before summarising.
const MAX_PREVIEW_ROWS: usize = 500;

/// The retention page: the rules as configured, what the last cleanup did,
/// and exactly what the next one would delete — with a button that deletes
/// that and nothing else.
pub fn admin_retention_page(urls: &UrlBuilder, view: &RetentionView) -> String {
    use crate::retention::Trigger;
    let rules = view.rules;
    let notice = match view.notice {
        RetentionNotice::None => String::new(),
        RetentionNotice::Done(o) => {
            let errors = if o.errors > 0 {
                format!(
                    " {} could not be deleted; the details are in the server log.",
                    o.errors
                )
            } else {
                String::new()
            };
            done_notice(
                false,
                &format!(
                    "Deleted {} version{}, freeing {}.{errors}",
                    o.deleted,
                    plural(o.deleted as i64),
                    human_size(o.freed),
                ),
            )
        }
        RetentionNotice::Changed => done_notice(
            true,
            "The feed changed since you looked, so nothing was deleted. Below is the list \
             as it is now.",
        ),
        RetentionNotice::Busy => done_notice(
            true,
            "A cleanup was already running, so nothing was deleted. Look again once it has \
             finished.",
        ),
    };
    let done = match view.notice {
        RetentionNotice::None => String::new(),
        RetentionNotice::Done(o) => format!(
            "Deleted {} version{} \u{2014} ",
            o.deleted,
            plural(o.deleted as i64)
        ),
        RetentionNotice::Changed | RetentionNotice::Busy => "Nothing deleted \u{2014} ".into(),
    };

    // When the scheduled cleanup comes next, and how soon: the first one
    // runs minutes after a start, which "every 24 h" alone read as
    // "tomorrow". Said once, in the heading below, not in the rules too.
    let next_run = next_cleanup(rules, view.next_run, view.now);
    let kv_rows = retention_rules(rules, None);

    let last = if view.running {
        "<p>A cleanup is running right now.</p>".to_string()
    } else {
        match view.last {
            None => {
                "<p class=\"muted\">No cleanup has run since the server started.</p>".to_string()
            }
            Some(r) => format!(
                "<p>Last cleanup {when} ({how}): deleted {n} version{s}, freed {freed}.</p>",
                when = escape_html(&r.finished.strftime("%Y-%m-%d %H:%M UTC").to_string()),
                how = match r.trigger {
                    Trigger::Schedule => "scheduled",
                    Trigger::Manual => "from this page",
                },
                n = r.outcome.deleted,
                s = plural(r.outcome.deleted as i64),
                freed = human_size(r.outcome.freed),
            ),
        }
    };

    let next = match view.preview {
        None => "<p>No rules are set, so a cleanup deletes nothing. Set \
                 <code>keep_latest_stable</code>, <code>keep_latest_prerelease</code> or \
                 <code>max_age_days</code> to give it some.</p>"
            .to_string(),
        Some(plan) if plan.planned.is_empty() => {
            "<p>Nothing to delete: every version is within the rules.</p>".to_string()
        }
        Some(plan) => {
            let mut table = String::from(
                "<div class=\"scroll\"><table class=\"atbl plan\"><thead><tr><th>Package</th>\
                 <th>Version</th><th>Added</th><th>Why</th><th>Frees</th></tr></thead><tbody>",
            );
            for p in plan.planned.iter().take(MAX_PREVIEW_ROWS) {
                let _ = write!(
                    table,
                    "<tr><td><a class=\"id\" href=\"{href}\">{id}</a></td>\
                     <td><span class=\"nw\">{v}</span></td><td class=\"muted\">{when}</td>\
                     <td>{why}</td><td class=\"muted\">{frees}</td></tr>",
                    href = escape_html(&urls.app(&format!(
                        "/admin/packages/{}",
                        enc_path(&p.id.to_lowercase())
                    ))),
                    id = escape_html(&p.id).replace('.', ".<wbr>"),
                    v = escape_html(&p.version.normalized()),
                    when = escape_html(&p.added.strftime("%Y-%m-%d").to_string()),
                    why = escape_html(&p.reason.describe()),
                    frees = if p.frees > 0 {
                        human_size(p.frees)
                    } else {
                        "Kept by another feed".to_string()
                    },
                );
            }
            table.push_str("</tbody></table></div>");
            let more = plan.planned.len().saturating_sub(MAX_PREVIEW_ROWS);
            let more = if more > 0 {
                format!("<p class=\"muted\">And {more} more not listed here.</p>")
            } else {
                String::new()
            };
            let n = plan.planned.len();
            let action = if rules.enabled {
                format!(
                    "<form class=\"run\" method=\"post\" action=\"{act}\" data-confirm=\"{confirm}\">\
                     <input type=\"hidden\" name=\"{CSRF_FIELD}\" value=\"{csrf}\">\
                     <input type=\"hidden\" name=\"plan\" value=\"{fp}\">\
                     <button type=\"submit\" class=\"danger\">{label}</button>\
                     </form>",
                    label = if n == 1 {
                        "Delete this version now".to_string()
                    } else {
                        format!("Delete these {n} versions now")
                    },
                    act = escape_html(&urls.app("/admin/retention/run")),
                    confirm = escape_html(&format!(
                        "Delete {n} version{} from this feed now? Versions no other feed \
                         holds are deleted for good.",
                        plural(n as i64)
                    )),
                    csrf = escape_html(view.csrf_token),
                    fp = escape_html(&plan.fingerprint()),
                )
            } else {
                "<p class=\"muted\">Retention is off (<code>enabled = false</code>), so nothing \
                 is deleted. To clean up only from this page, set <code>enabled = true</code> \
                 and <code>interval_hours = 0</code>.</p>"
                    .to_string()
            };
            // "freeing 0 B" read like a fault: say why nothing is freed.
            let summary = match (plan.frees(), n) {
                (0, 1) => "1 version would be removed from this feed; its file stays, \
                           since another feed holds it."
                    .to_string(),
                (0, n) => format!(
                    "{n} versions would be removed from this feed; their files stay, since \
                     other feeds hold them."
                ),
                (freed, n) => format!(
                    "{n} version{} would be deleted, freeing {}.",
                    plural(n as i64),
                    human_size(freed)
                ),
            };
            format!("<p>{summary}</p>{table}{more}{action}")
        }
    };

    let pinned = match view.preview {
        Some(plan) if !plan.pinned.is_empty() => {
            let mut list = String::from("<ul class=\"rank\">");
            for (id, v) in &plan.pinned {
                let _ = write!(
                    list,
                    "<li><span><a class=\"id\" href=\"{href}\">{eid}</a> \
                     <span class=\"muted\">{v}</span></span></li>",
                    href = escape_html(
                        &urls.app(&format!("/admin/packages/{}", enc_path(&id.to_lowercase())))
                    ),
                    eid = escape_html(id),
                    v = escape_html(&v.normalized()),
                );
            }
            list.push_str("</ul>");
            format!("<div class=\"card\"><h2>Pinned, kept regardless</h2>{list}</div>")
        }
        _ => String::new(),
    };

    let next_heading = match &next_run {
        Some((when, _)) => format!("Next cleanup: {}", escape_html(when)),
        None if rules.enabled => "Next cleanup: only when started here".to_string(),
        None => "Next cleanup".to_string(),
    };
    // Within the hour, and with something to delete: said above the list.
    let imminent = match (&next_run, view.preview) {
        (Some((_, minutes)), Some(plan)) if *minutes < 60 && !plan.planned.is_empty() => format!(
            "<p class=\"notice warn\">The scheduled cleanup deletes the versions listed \
             below in {minutes} min. Pin a version to keep it, or set \
             <code>interval_hours = 0</code> and restart to stop the schedule.</p>"
        ),
        _ => String::new(),
    };
    let body = format!(
        "<nav class=\"crumbs\" aria-label=\"Breadcrumb\">\
         <a href=\"{admin}\">Admin</a> <span aria-hidden=\"true\">/</span> <span>Retention</span></nav>\
         <h1 class=\"title\">Retention</h1>{notice}\
         <div class=\"card\"><h2>Rules</h2>{kv_rows}\
         <p class=\"muted\">Set in the configuration file, under <code>[retention]</code> or a \
         feed's <code>[feeds.retention]</code>. The newest version of every package is always \
         kept, and pinned versions are kept whatever the rules say. The rules count only what \
         clients can download: pending and disabled versions are neither counted nor \
         deleted.</p>{last}</div>\
         <div class=\"card\"><h2>{next_heading}</h2>{imminent}{next}</div>{pinned}",
        admin = escape_html(&urls.app("/admin")),
    );
    layout(
        urls,
        &format!("{done}Retention \u{2014} YANuget"),
        ADMIN_NAV,
        &body,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::web::ui::fixtures::{dashboard, feed_version, overview_of, sample, text_of};
    use crate::web::ui::layout::COPY_SCRIPT_BODY;
    use crate::web::ui::package::{detail_page, Detail};

    /// `D1-5`: disabled and pinned versions show on the dashboard, and the
    /// disabled have a filter of their own.
    #[test]
    fn the_dashboard_shows_disabled_and_pinned_versions() {
        let urls = UrlBuilder::new("https://host");
        let mut overview = overview_of(&[("Off.Pkg", 2, 0, 0)]);
        overview.packages[0].disabled = 1;
        overview.packages[0].pinned = 2;
        overview.packages[0].unlisted = 3;
        overview.disabled = 1;
        let html = admin_dashboard_page(&urls, &overview, &dashboard(AdminFilter::Disabled, 0, 20));
        // `D2-7`: and the unlisted, which come back only from the admin area.
        // `D3-5`: dotted means unlisted here as in the gallery; disabled is
        // struck through.
        assert!(
            html.contains(
                "<span class=\"badge off\">1 disabled</span> \
                 <span class=\"badge pin\">2 pinned</span> \
                 <span class=\"badge un\">3 unlisted</span>"
            ),
            "{html}"
        );
        assert!(
            html.contains(
                "<a href=\"/admin?filter=disabled\" aria-current=\"true\">Disabled (1)</a>"
            ),
            "{html}"
        );
        assert!(
            html.contains("<title>Admin: disabled \u{2014} YANuget</title>"),
            "{html}"
        );
    }

    /// `D1-2`, `D1-10`: every row's buttons carry the version in their
    /// names, unseen; the download count says what it counts where the
    /// column heads are hidden; a long id may break after its dots.
    #[test]
    fn row_buttons_name_their_version() {
        let urls = UrlBuilder::new("https://host");
        let mut unlisted = sample();
        unlisted.listed = false;
        let versions = vec![feed_version(unlisted, true, false)];
        let html = admin_package_page(
            &urls,
            "Contoso.Utils",
            &versions,
            &AdminPackageExtras::default(),
            "tok",
        );
        // `D2-7`: the page says what unlisted means and what List again does.
        assert!(
            html.contains("still restore by exact version; List again shows them in search."),
            "{html}"
        );
        for label in ["Approve", "Disable", "Pin", "List again", "Delete"] {
            assert!(
                html.contains(&format!("{label}<span class=\"vh\"> 1.0.0</span></button>")),
                "{label}: {html}"
            );
        }
        assert!(
            html.contains("<span class=\"unit\"> downloads</span>"),
            "{html}"
        );
        assert!(
            html.contains("<span>Contoso.<wbr>Utils</span></nav>"),
            "{html}"
        );
        // The selection form's buttons act on what is ticked: no version.
        assert!(
            html.contains("value=\"disable\">Disable</button>"),
            "{html}"
        );
    }

    /// `D1-3`: what an action did, or that it changed nothing.
    #[test]
    fn an_action_notice_says_what_happened() {
        let notice = |op, unchanged| ActionNotice {
            op,
            id: "A.<b>".into(),
            versions: vec!["1.0.0".into()],
            unchanged,
            already: Vec::new(),
            file: None,
        };
        assert_eq!(
            notice(VersionOp::Pin, false).render(),
            "<p id=\"done\" class=\"notice\" role=\"status\" tabindex=\"-1\">Pinned \
             A.&lt;b&gt; 1.0.0: retention never deletes it.</p>"
        );
        assert_eq!(notice(VersionOp::Pin, false).short(), "Pinned 1.0.0");
        assert_eq!(
            notice(VersionOp::Relist, false).short(),
            "Listed 1.0.0 again"
        );
        assert!(notice(VersionOp::Approve, true)
            .render()
            .contains("A.&lt;b&gt; 1.0.0 was already approved; nothing changed."));
        assert_eq!(notice(VersionOp::Approve, true).short(), "Nothing changed");
        for op in [
            "approve", "enable", "disable", "pin", "unpin", "relist", "delete", "detach",
        ] {
            assert_eq!(VersionOp::parse(op).map(VersionOp::as_str), Some(op));
        }
        assert_eq!(VersionOp::parse("promote"), None);
    }

    /// `D2-4`: a selection's notice names how many versions, and which, up
    /// to a limit; a detach names the file.
    #[test]
    fn a_notice_after_a_selection_or_a_detach_names_what_it_did() {
        let mut many = ActionNotice {
            op: VersionOp::Pin,
            id: "Acme.Logging".into(),
            versions: vec!["2.7.4".into(), "2.8.0".into()],
            unchanged: false,
            already: Vec::new(),
            file: None,
        };
        assert!(
            many.render().contains(
                ">Pinned 2 versions of Acme.Logging (2.7.4, 2.8.0): retention never deletes \
                 them.</p>"
            ),
            "{}",
            many.render()
        );
        assert_eq!(many.short(), "Pinned 2 versions");
        many.op = VersionOp::Relist;
        assert!(many
            .render()
            .contains("again: they show in search and version lists."));
        many.versions = (0..12).map(|i| format!("1.0.{i}")).collect();
        assert!(
            many.render().contains("1.0.9 and 2 more) again: they show"),
            "{}",
            many.render()
        );
        let detach = ActionNotice {
            op: VersionOp::Detach,
            id: "Acme.Logging".into(),
            versions: vec!["2.8.0".into()],
            unchanged: false,
            already: Vec::new(),
            file: Some("setup<.iso".into()),
        };
        assert!(
            detach
                .render()
                .contains(">Deleted the file setup&lt;.iso from Acme.Logging 2.8.0.</p>"),
            "{}",
            detach.render()
        );
        assert_eq!(detach.short(), "Deleted setup<.iso");
    }

    /// `D3-8`: the dashboard's help names only the actions the feed offers,
    /// and listing again among them.
    #[test]
    fn the_dashboard_help_names_only_actions_the_feed_has() {
        let urls = UrlBuilder::new("https://host");
        let plain = admin_dashboard_page(
            &urls,
            &overview_of(&[("Plain.Pkg", 1, 0, 0)]),
            &dashboard(AdminFilter::All, 0, 20),
        );
        assert!(
            plain.contains(
                "Pick a package to disable, pin or delete its versions, or to list unlisted ones \
                 again."
            ),
            "{plain}"
        );
        let all = admin_dashboard_page(
            &urls,
            &overview_of(&[("Waits.Pkg", 1, 1, 0)]),
            &DashboardView {
                moves: true,
                ..dashboard(AdminFilter::All, 0, 20)
            },
        );
        assert!(
            all.contains("Pick a package to approve, disable, pin, delete, copy or move its"),
            "{all}"
        );
    }

    /// `D3-3`: a selection's notice counts the versions that changed and
    /// names those that already were in that state, rather than claim a
    /// change for all of them.
    #[test]
    fn a_notice_after_a_selection_counts_only_what_changed() {
        let mut some = ActionNotice {
            op: VersionOp::Pin,
            id: "Acme.Logging".into(),
            versions: vec!["2.7.4".into(), "2.8.0".into()],
            unchanged: false,
            already: vec!["2.7.4".into()],
            file: None,
        };
        assert!(
            some.render().contains(
                ">Pinned 1 of 2 versions of Acme.Logging (2.8.0): retention never deletes \
                 it. 2.7.4 was already pinned.</p>"
            ),
            "{}",
            some.render()
        );
        assert_eq!(some.short(), "Pinned 2.8.0");
        some.op = VersionOp::Enable;
        some.versions.push("3.0.0".into());
        assert!(
            some.render().contains(
                ">Enabled 2 of 3 versions of Acme.Logging (2.8.0, 3.0.0): clients can download \
                 them again. 2.7.4 was already enabled.</p>"
            ),
            "{}",
            some.render()
        );
        // None changed: said as such.
        let none = ActionNotice {
            unchanged: true,
            already: Vec::new(),
            ..some
        };
        assert!(
            none.render()
                .contains("(2.7.4, 2.8.0, 3.0.0) were already enabled; nothing changed."),
            "{}",
            none.render()
        );
        assert_eq!(none.short(), "Nothing changed");
    }

    #[test]
    fn the_dashboard_marks_pending_and_flagged_and_filters_by_them() {
        let urls = UrlBuilder::new("https://host");
        let overview = overview_of(&[
            ("Waits.<b>", 3, 2, 0),
            ("Flagged.Pkg", 1, 0, 1),
            ("Plain.Pkg", 1, 0, 0),
        ]);
        let html = admin_dashboard_page(&urls, &overview, &dashboard(AdminFilter::All, 0, 20));
        // Escaped like every id, with its counts as badges.
        assert!(
            html.contains(
                "<li><span><a class=\"id\" href=\"/admin/packages/waits.%3Cb%3E\">\
                 Waits.&lt;b&gt;</a> <span class=\"badge pend\">2 pending</span></span>\
                 <span class=\"muted\">3 versions</span></li>"
            ),
            "{html}"
        );
        assert!(
            html.contains(" <span class=\"badge flag\" title=\"policy\">1 flagged</span>"),
            "{html}"
        );
        assert!(html.contains(">Plain.Pkg</a></span><span class=\"muted\">1 version</span>"));
        // The filters, with what each would show, and the current one marked.
        assert!(
            html.contains(
                "<nav class=\"sort\" aria-label=\"Filter\">Show <span class=\"seg\">\
                 <a href=\"/admin\" aria-current=\"true\">All (3)</a>\
                 <a href=\"/admin?filter=pending\">Pending (1)</a>\
                 <a href=\"/admin?filter=flagged\">Flagged (1)</a>\
                 <a href=\"/admin?filter=disabled\">Disabled (0)</a></span></nav>"
            ),
            "{html}"
        );
        assert!(
            html.contains("<title>Admin \u{2014} YANuget</title>"),
            "{html}"
        );
        // Three packages need no pager.
        assert!(!html.contains("class=\"pager\""), "{html}");

        // A filtered page says so, and its pager keeps the filter.
        let mut overview = overview_of(&[("Waits.Pkg", 3, 2, 0)]);
        overview.total = 60;
        overview.pending = 45;
        let html = admin_dashboard_page(&urls, &overview, &dashboard(AdminFilter::Pending, 20, 20));
        assert!(
            html.contains("<a href=\"/admin?filter=pending\" aria-current=\"true\">"),
            "{html}"
        );
        assert!(
            html.contains("<title>Admin: pending, page 2 of 3 \u{2014} YANuget</title>"),
            "{html}"
        );
        assert!(
            html.contains(
                "<a class=\"btn\" href=\"/admin?filter=pending\">\
                 <span aria-hidden=\"true\">\u{2190}</span> Previous</a>"
            ),
            "{html}"
        );
        assert!(
            html.contains("href=\"/admin?filter=pending&amp;skip=40\">Next"),
            "{html}"
        );
        assert!(html.contains("21\u{2013}21 of 45"), "{html}");
        assert!(
            html.contains(
                "<form method=\"get\" action=\"/admin\">\
                 <input type=\"hidden\" name=\"filter\" value=\"pending\">"
            ),
            "{html}"
        );
        // A page size other than the configured one is carried.
        let html = admin_dashboard_page(&urls, &overview, &dashboard(AdminFilter::All, 0, 50));
        assert!(
            html.contains("href=\"/admin?filter=flagged&amp;take=50\""),
            "{html}"
        );
        // GET forms only: the dashboard changes nothing, so it has no token.
        assert!(!html.contains("method=\"post\""), "{html}");
    }

    #[test]
    fn the_dashboard_says_what_an_empty_filter_or_page_means() {
        let urls = UrlBuilder::new("https://host");
        let none = admin_dashboard_page(
            &urls,
            &Default::default(),
            &dashboard(AdminFilter::Pending, 0, 20),
        );
        assert!(none.contains("No packages published yet."), "{none}");
        assert!(!none.contains("aria-label=\"Filter\""), "{none}");

        let mut overview = overview_of(&[]);
        overview.total = 2;
        let html = admin_dashboard_page(&urls, &overview, &dashboard(AdminFilter::Flagged, 0, 20));
        assert!(html.contains("<h2>No version is flagged</h2>"), "{html}");
        assert!(
            html.contains("<a href=\"/admin\">Show every package</a>"),
            "{html}"
        );

        overview.pending = 1;
        let html = admin_dashboard_page(&urls, &overview, &dashboard(AdminFilter::Pending, 40, 20));
        assert!(
            html.contains("<h2>There is nothing on this page</h2>"),
            "{html}"
        );
        assert!(
            html.contains("<a href=\"/admin?filter=pending\">Back to the first page</a>"),
            "{html}"
        );
    }

    #[test]
    fn the_admin_page_acts_on_the_selected_versions() {
        let urls = UrlBuilder::new("https://host");
        let mut beta = sample();
        beta.version = crate::version::NuGetVersion::parse("2.0.0-beta").unwrap();
        let versions = vec![
            feed_version(sample(), false, false),
            feed_version(beta, false, false),
        ];
        let html = admin_package_page(
            &urls,
            "Contoso.Utils",
            &versions,
            &AdminPackageExtras::default(),
            "tok",
        );
        // One box per version, belonging to the form below the table.
        for v in ["1.0.0", "2.0.0-beta"] {
            assert!(
                html.contains(&format!(
                    "<input type=\"checkbox\" name=\"v\" value=\"{v}\" form=\"bulk\""
                )),
                "{v}: {html}"
            );
        }
        assert!(
            html.contains(
                "<form id=\"bulk\" class=\"bulk\" method=\"post\" \
                 action=\"/admin/packages/contoso.utils\""
            ),
            "{html}"
        );
        assert!(html.contains("<input type=\"hidden\" name=\"_csrf\" value=\"tok\">"));
        // Enter submits with the first button, so that one must be harmless;
        // Delete asks first.
        let first = html.split("id=\"bulk\"").nth(1).unwrap();
        let first = first.split("<button").nth(1).unwrap();
        assert!(first.contains("value=\"enable\""), "{first}");
        assert!(html.contains("value=\"delete\" class=\"danger\" data-confirm="));
        // No other feed to hand versions to: no copy or move.
        assert!(!html.contains("value=\"move\""), "{html}");
        // Each servable version links to its package file.
        assert!(
            html.contains(
                "<a class=\"btn\" href=\"https://host/v3/package/contoso.utils/2.0.0-beta/\
                 contoso.utils.2.0.0-beta.nupkg\" aria-label=\"Download 2.0.0-beta\">Download</a>"
            ),
            "{html}"
        );

        let targets = ["stable".to_string()];
        let html = admin_package_page(
            &urls,
            "Contoso.Utils",
            &versions,
            &AdminPackageExtras {
                transfer_targets: &targets,
                ..Default::default()
            },
            "tok",
        );
        assert!(
            html.contains("<option value=\"stable\">stable</option>"),
            "{html}"
        );
        assert!(html.contains("name=\"op\" value=\"copy\""), "{html}");
        assert!(html.contains("name=\"op\" value=\"move\""), "{html}");
        // The confirmation is read off the button that submitted.
        assert!(COPY_SCRIPT_BODY.contains("e.submitter"));
    }

    #[test]
    fn admin_pages_render_actions() {
        let urls = UrlBuilder::new("https://host");
        let dash = admin_dashboard_page(
            &urls,
            &overview_of(&[("Contoso.Utils", 1, 0, 0)]),
            &dashboard(AdminFilter::All, 0, 20),
        );
        assert!(dash.contains("/admin/packages/contoso.utils"));

        let mut disabled = sample();
        disabled.enabled = false;
        let versions = vec![
            feed_version(sample(), false, false),
            feed_version(disabled, false, false),
        ];
        let pkg = admin_package_page(
            &urls,
            "Contoso.Utils",
            &versions,
            &AdminPackageExtras::default(),
            "tok",
        );
        assert!(pkg.contains("/disable"));
        assert!(pkg.contains("/enable"));
        assert!(pkg.contains("/delete"));
        assert!(pkg.contains("<span class=\"badge off\">disabled</span>")); // the disabled one
        assert!(pkg.contains("badge ok")); // the active one
    }

    #[test]
    fn the_admin_page_pins_and_says_what_the_next_cleanup_deletes() {
        let urls = UrlBuilder::new("https://host");
        let mut old = sample();
        old.version = crate::version::NuGetVersion::parse("0.9.0").unwrap();
        let mut pinned = feed_version(sample(), false, false);
        pinned.pinned = true;
        let versions = vec![pinned, feed_version(old.clone(), false, false)];
        let plan = [crate::retention::Pruned {
            version: old.version.clone(),
            reason: crate::retention::PruneReason {
                beyond_newest: None,
                older_than_days: Some(30),
            },
        }];
        let html = admin_package_page(
            &urls,
            "Contoso.Utils",
            &versions,
            &AdminPackageExtras {
                retention_plan: &plan,
                ..Default::default()
            },
            "tok",
        );
        assert!(
            html.contains("<span class=\"badge pin\">pinned</span>"),
            "{html}"
        );
        assert!(
            html.contains("/admin/packages/contoso.utils/1.0.0/unpin"),
            "{html}"
        );
        assert!(
            html.contains("/admin/packages/contoso.utils/0.9.0/pin"),
            "{html}"
        );
        assert!(
            html.contains("The next cleanup deletes this: older than 30 days."),
            "{html}"
        );
        // Deleting a pinned version says what a pin does and does not do.
        assert!(
            html.contains("is pinned, which only keeps it from retention"),
            "{html}"
        );
        assert!(html.contains("name=\"op\" value=\"pin\""), "{html}");
    }

    #[test]
    fn attached_files_are_listed_with_a_script_and_can_be_deleted() {
        let urls = UrlBuilder::new("https://host");
        let p = sample();
        let file = PackageFile {
            lower_id: "contoso.utils".into(),
            normalized_version: "1.0.0".into(),
            name: "base.wim".into(),
            sha256: "ab".repeat(32),
            size: 4 * 1024 * 1024 * 1024,
            uploaded: jiff::Timestamp::now(),
            downloads: 3,
        };
        let files = [file];
        let page = detail_page(
            &urls,
            std::slice::from_ref(&p),
            &p,
            &Detail {
                primary_client: "choco",
                files: &files,
                ..Default::default()
            },
        );
        let url = "https://host/files/contoso.utils/1.0.0/base.wim";
        assert!(
            page.contains(&format!("<a class=\"id\" href=\"{url}\">base.wim</a>")),
            "{page}"
        );
        assert!(page.contains("4.0 GB"), "{page}");
        // The script is escaped once, so the clipboard gets exactly this.
        let script = page
            .split("<pre><code>")
            .find(|s| s.contains("Start-BitsTransfer"))
            .and_then(|s| s.split("</code>").next())
            .map(text_of)
            .unwrap_or_else(|| panic!("no script: {page}"));
        assert!(script.contains(&format!(
            "Start-BitsTransfer -Source '{url}' -Destination $file"
        )));
        assert!(script.contains(&format!(
            "-Checksum '{}' -ChecksumType sha256",
            "ab".repeat(32)
        )));
        assert!(page.contains("aria-label=\"Copy the download script\""));

        let admin = admin_package_page(
            &urls,
            "Contoso.Utils",
            &[feed_version(sample(), false, false)],
            &AdminPackageExtras {
                files_enabled: true,
                files: &files,
                ..Default::default()
            },
            "tok",
        );
        assert!(
            admin.contains("action=\"/admin/packages/contoso.utils/1.0.0/files/base.wim/delete\""),
            "{admin}"
        );
        // `D3-6`: each file's button carries its name, as the versions' do.
        assert!(
            admin.contains("class=\"danger\">Delete<span class=\"vh\"> base.wim</span></button>"),
            "{admin}"
        );
        assert!(
            admin.contains("Install scripts that fetch it will fail."),
            "{admin}"
        );
        // With the feature off, the admin page does not mention files.
        let off = admin_package_page(
            &urls,
            "Contoso.Utils",
            &[feed_version(sample(), false, false)],
            &AdminPackageExtras::default(),
            "tok",
        );
        assert!(!off.contains("<h2>Files</h2>"), "{off}");
    }

    #[test]
    fn the_retention_page_shows_the_plan_and_deletes_only_when_enabled() {
        use crate::retention::{Planned, Preview, PruneReason};
        let urls = UrlBuilder::new("https://host");
        let plan = Preview {
            planned: vec![Planned {
                id: "Old.Pkg".into(),
                version: crate::version::NuGetVersion::parse("1.0.0").unwrap(),
                added: jiff::Timestamp::now(),
                reason: PruneReason {
                    beyond_newest: Some((2, false)),
                    older_than_days: None,
                },
                frees: 2048,
            }],
            pinned: vec![(
                "Lts.Pkg".into(),
                crate::version::NuGetVersion::parse("3.1.0").unwrap(),
            )],
        };
        let mut rules = crate::config::RetentionConfig {
            keep_latest_stable: Some(2),
            ..Default::default()
        };
        let page = |rules: &crate::config::RetentionConfig, notice| {
            admin_retention_page(
                &urls,
                &RetentionView {
                    rules,
                    last: None,
                    running: false,
                    next_run: None,
                    now: jiff::Timestamp::now(),
                    preview: Some(&plan),
                    csrf_token: "tok",
                    notice,
                },
            )
        };
        let off = page(&rules, RetentionNotice::None);
        assert!(off.contains("beyond the newest 2 stable versions"), "{off}");
        assert!(
            off.contains("1 version would be deleted, freeing 2.0 KB."),
            "{off}"
        );
        assert!(off.contains(">Lts.Pkg</a>"), "{off}");
        // `D2-2`: a long id may break after its dots.
        assert!(off.contains(">Old.<wbr>Pkg</a>"), "{off}");
        // Off: the plan is shown, but there is nothing to press.
        assert!(!off.contains("/admin/retention/run"), "{off}");

        rules.enabled = true;
        let on = page(&rules, RetentionNotice::None);
        assert!(on.contains("action=\"/admin/retention/run\""), "{on}");
        assert!(
            on.contains(&format!("name=\"plan\" value=\"{}\"", plan.fingerprint())),
            "{on}"
        );
        assert!(on.contains("<input type=\"hidden\" name=\"_csrf\" value=\"tok\">"));

        // `P1-6`: when the scheduled sweep runs, not only how often, and a
        // warning above the list when that is within the hour.
        rules.interval_hours = 24;
        let now = jiff::Timestamp::from_second(1_700_000_000).unwrap();
        let soon = admin_retention_page(
            &urls,
            &RetentionView {
                rules: &rules,
                last: None,
                running: false,
                next_run: Some(now + jiff::SignedDuration::from_mins(14)),
                now,
                preview: Some(&plan),
                csrf_token: "tok",
                notice: RetentionNotice::None,
            },
        );
        assert!(
            soon.contains("<h2>Next cleanup: 2023-11-14 22:27 UTC (in 14 min)</h2>"),
            "{soon}"
        );
        // `P2-12`, `D2-10`: said once, in the heading, not in the rules too.
        assert_eq!(soon.matches("2023-11-14 22:27 UTC").count(), 1, "{soon}");
        assert!(
            soon.contains("<b>Scheduled cleanup</b>Every 24 h<"),
            "{soon}"
        );
        assert!(
            soon.contains("deletes the versions listed below in 14 min"),
            "{soon}"
        );
        rules.interval_hours = 0;
        let by_hand = page(&rules, RetentionNotice::None);
        assert!(
            by_hand.contains("<h2>Next cleanup: only when started here</h2>"),
            "{by_hand}"
        );
        assert!(!by_hand.contains("notice warn"), "{by_hand}");

        let changed = page(&rules, RetentionNotice::Changed);
        assert!(changed.contains("nothing was deleted"), "{changed}");
        let done = page(
            &rules,
            RetentionNotice::Done(crate::retention::Outcome {
                deleted: 3,
                freed: 1024,
                errors: 0,
            }),
        );
        assert!(
            done.contains("Deleted 3 versions, freeing 1.0 KB."),
            "{done}"
        );
        assert!(
            done.contains("<title>Deleted 3 versions \u{2014} Retention"),
            "{done}"
        );

        // `P2-12`: nothing freed is no fault: another feed holds the file.
        let mut shared = plan.clone();
        shared.planned[0].frees = 0;
        let html = admin_retention_page(
            &urls,
            &RetentionView {
                rules: &rules,
                last: None,
                running: false,
                next_run: None,
                now: jiff::Timestamp::now(),
                preview: Some(&shared),
                csrf_token: "tok",
                notice: RetentionNotice::None,
            },
        );
        assert!(
            html.contains(
                "<p>1 version would be removed from this feed; its file stays, since another \
                 feed holds it.</p>"
            ),
            "{html}"
        );
        assert!(!html.contains("0 B"), "{html}");
    }

    #[test]
    fn admin_page_shows_pending_and_promote() {
        let urls = UrlBuilder::new("https://host");
        let versions = vec![feed_version(sample(), true, true)];
        let pkg = admin_package_page(
            &urls,
            "Contoso.Utils",
            &versions,
            &AdminPackageExtras {
                promote_target: Some("stable"),
                ..Default::default()
            },
            "tok",
        );
        assert!(pkg.contains("/approve"));
        assert!(pkg.contains("/promote"));
        assert!(pkg.contains("pending"));
        assert!(pkg.contains("flagged"));
    }

    #[test]
    fn a_version_the_target_holds_says_so_instead_of_offering_promote() {
        let urls = UrlBuilder::new("https://host");
        let versions = vec![feed_version(sample(), false, false)];
        let page = |in_target: &[(String, bool)]| {
            admin_package_page(
                &urls,
                "Contoso.Utils",
                &versions,
                &AdminPackageExtras {
                    promote_target: Some("stable"),
                    in_target,
                    ..Default::default()
                },
                "tok",
            )
        };
        let v = sample().normalized_version();
        let pending = page(&[(v.clone(), true)]);
        assert!(pending.contains("pending in stable"), "{pending}");
        assert!(!pending.contains("/promote"));
        let live = page(&[(v, false)]);
        assert!(live.contains(">in stable<"), "{live}");
        assert!(!live.contains("/promote"));
        assert!(page(&[]).contains("/promote"));
    }

    #[test]
    fn a_promotion_into_a_gated_feed_says_where_to_approve_it() {
        let urls = UrlBuilder::new("https://host");
        let versions = vec![feed_version(sample(), false, false)];
        let page = |notice: &TransferNotice| {
            admin_package_page(
                &urls,
                "Contoso.Utils",
                &versions,
                &AdminPackageExtras {
                    notice: Some(notice),
                    ..Default::default()
                },
                "tok",
            )
        };
        let mut notice = TransferNotice {
            op: TransferOp::Promote,
            target: "stable".into(),
            target_admin: "/stable/admin/packages/contoso.utils".into(),
            version: Some("1.0.0".into()),
            added: 0,
            pending: 1,
            present: 0,
        };
        let pending = page(&notice);
        assert!(
            pending.contains("Promoted Contoso.Utils 1.0.0 to stable. It is pending there"),
            "{pending}"
        );
        assert!(pending.contains("href=\"/stable/admin/packages/contoso.utils\""));

        notice.pending = 0;
        notice.added = 1;
        assert!(page(&notice).contains("Promoted Contoso.Utils 1.0.0 to stable.</p>"));

        notice.added = 0;
        notice.present = 1;
        assert!(page(&notice).contains("stable already holds Contoso.Utils 1.0.0"));

        let bulk = TransferNotice {
            op: TransferOp::Move,
            version: None,
            added: 1,
            pending: 2,
            present: 1,
            ..notice
        };
        let moved = page(&bulk);
        assert!(
            moved.contains("Moved 4 versions to stable. 1 was already there"),
            "{moved}"
        );
        assert!(moved.contains("2 are pending there"), "{moved}");
    }
}
