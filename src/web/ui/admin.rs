//! The admin area's pages: the dashboard, a package's versions with their
//! actions, and the retention page.

use super::escape::{enc_path, escape_html};
use super::format::{group_digits, human_size, id_prefix_list, kv, kv_html, plural};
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
pub struct DashboardView {
    pub filter: AdminFilter,
    pub skip: i64,
    pub take: i64,
    /// The configured page size (`gallery_page_size`).
    pub default_take: i64,
}

impl DashboardView {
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
    let bar = format!("<div class=\"bar\"><h1 class=\"title\">Admin</h1>{retention}</div>");
    if overview.total == 0 {
        let body = format!("{bar}<p class=\"muted\">No packages published yet.</p>");
        return layout(urls, "Admin \u{2014} YANuget", ADMIN_NAV, &body);
    }

    // One click each, from the first page, as the gallery's orders are.
    let mut links = String::new();
    for (filter, label) in [
        (AdminFilter::All, "All"),
        (AdminFilter::Pending, "Pending"),
        (AdminFilter::Flagged, "Flagged"),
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
    let body = format!(
        "{bar}<p class=\"muted\">Pick a package to approve, disable, pin, delete or move its \
         versions.</p>{filters}<div class=\"card\">{list}{pager}</div>"
    );

    // A filter or a later page has a title of its own, as in the gallery.
    let pages = (matching + view.take - 1) / view.take;
    let current = view.skip / view.take + 1;
    let filtered = match view.filter {
        AdminFilter::All => String::new(),
        AdminFilter::Pending => ": pending".into(),
        AdminFilter::Flagged => ": flagged".into(),
    };
    let title = if current > 1 && !overview.packages.is_empty() {
        format!("Admin{filtered}, page {current} of {pages} \u{2014} YANuget")
    } else {
        format!("Admin{filtered} \u{2014} YANuget")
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
        format!(
            "<p class=\"notice{}\" role=\"status\">{text}</p>",
            if warn { " warn" } else { "" }
        )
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
    let button = |v: &str, op: &str, label: &str| {
        format!(
            "<form method=\"post\" action=\"{}\">{csrf}<button type=\"submit\">{label}</button></form>",
            action(v, op)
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
            "<span class=\"badge un\">disabled</span>".to_string()
        } else if p.listed {
            "<span class=\"badge ok\">active</span>".to_string()
        } else {
            "<span class=\"badge\">unlisted</span>".to_string()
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
                     <button type=\"submit\">Approve</button></form>",
                    action(&v, "approve")
                );
            } else {
                // Not refused: the reviewer may know better (a file attached
                // under another name, a report from an older run). Asked.
                let _ = write!(
                    actions,
                    "<form method=\"post\" action=\"{a}\" data-confirm=\"{confirm}\">{csrf}{build}\
                     <button type=\"submit\">Approve</button></form>",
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
             <button type=\"submit\" class=\"danger\">Delete</button></form>",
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
             <td class=\"muted\">{dl}</td>\
             <td><div class=\"actions\">{actions}</div></td></tr>",
            pre = if p.is_prerelease() {
                "<span class=\"badge pre\">prerelease</span> "
            } else {
                ""
            },
            dl = group_digits(p.downloads as i64),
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
         <a href=\"{admin}\">Admin</a> <span aria-hidden=\"true\">/</span> <span>{eid}</span></nav>\
         <div class=\"bar\"><h1 class=\"title\">{eid}</h1>\
         <a href=\"{gallery}\">Open in the gallery</a></div>{notice}\
         <p class=\"muted\">Disabled and pending versions are hidden from clients and not \
         downloadable. A pinned version is never deleted by retention. Delete removes this \
         feed's membership; moving keeps the files, since the other feed then holds them.</p>\
         <div class=\"card\"><div class=\"scroll\"><table class=\"atbl vers\">\
         <thead><tr><th class=\"pick\"><input type=\"checkbox\" class=\"all\" \
         aria-label=\"Select every version\" hidden></th>\
         <th>Version</th><th>Status</th><th>Downloads</th><th>Actions</th></tr></thead>\
         <tbody>{rows}</tbody></table></div>{bulk}</div>{reports}{files}",
        admin = escape_html(&urls.app("/admin")),
        gallery = escape_html(&urls.app(&format!("/packages/{}", enc_path(&lower)))),
        eid = escape_html(id),
        notice = extras.notice.map(|n| n.render(id)).unwrap_or_default(),
        reports = admin_reports(id, extras),
        files = admin_files(urls, id, extras, &csrf),
    );
    layout(urls, &format!("Admin \u{2014} {id}"), ADMIN_NAV, &body)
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
             <button type=\"submit\" class=\"danger\">Delete</button></form></div></td></tr>",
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
    let on_off = |b: bool| if b { "On" } else { "Off" };
    let limit = |n: Option<usize>| match n {
        Some(n) => format!("{n} per package"),
        None => "No limit".to_string(),
    };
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
            format!(
                "<p class=\"notice\" role=\"status\">Deleted {} version{}, freeing {}.{errors}</p>",
                o.deleted,
                plural(o.deleted as i64),
                human_size(o.freed),
            )
        }
        RetentionNotice::Changed => "<p class=\"notice warn\" role=\"status\">The feed changed \
            since you looked, so nothing was deleted. Below is the list as it is now.</p>"
            .to_string(),
        RetentionNotice::Busy => "<p class=\"notice warn\" role=\"status\">A cleanup was already \
            running, so nothing was deleted. Look again once it has finished.</p>"
            .to_string(),
    };

    let mut kv_rows = String::from("<div class=\"kv wide\">");
    kv_rows.push_str(&kv("Retention", on_off(rules.enabled)));
    kv_rows.push_str(&kv(
        "Newest stable versions kept",
        &limit(rules.keep_latest_stable),
    ));
    kv_rows.push_str(&kv(
        "Newest pre-release versions kept",
        &limit(rules.keep_latest_prerelease),
    ));
    kv_rows.push_str(&kv(
        "Maximum age",
        &match rules.max_age_days {
            Some(d) => format!("{d} day{}", plural(d as i64)),
            None => "No limit".to_string(),
        },
    ));
    kv_rows.push_str(&kv(
        "Ids never pruned",
        &id_prefix_list(&rules.exclude_id_prefixes),
    ));
    kv_rows.push_str(&kv(
        "Scheduled cleanup",
        &if rules.enabled && rules.interval_hours > 0 {
            format!("Every {} h", rules.interval_hours)
        } else {
            "Off".to_string()
        },
    ));
    kv_rows.push_str(&kv(
        "After each push",
        on_off(rules.enabled && rules.prune_on_push),
    ));
    kv_rows.push_str("</div>");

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
                    id = escape_html(&p.id),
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
            format!(
                "<p>{n} version{s} would be deleted, freeing {freed}.</p>{table}{more}{action}",
                s = plural(n as i64),
                freed = human_size(plan.frees()),
            )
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
         <div class=\"card\"><h2>Next cleanup</h2>{next}</div>{pinned}",
        admin = escape_html(&urls.app("/admin")),
    );
    layout(urls, "Retention \u{2014} YANuget", ADMIN_NAV, &body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::web::ui::fixtures::{dashboard, feed_version, overview_of, sample, text_of};
    use crate::web::ui::layout::COPY_SCRIPT_BODY;
    use crate::web::ui::package::{detail_page, Detail};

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
                 <a href=\"/admin?filter=flagged\">Flagged (1)</a></span></nav>"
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
        assert!(pkg.contains("badge un")); // the disabled one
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
