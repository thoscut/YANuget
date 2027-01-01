//! Small formatting helpers shared by the pages: counts, sizes, truncation
//! and the key/value rows of the settings and retention pages.

use super::escape::escape_html;

/// `""` or `"s"`, so counts read as "1 package" rather than "1 package(s)".
pub(super) fn plural(n: i64) -> &'static str {
    if n == 1 {
        ""
    } else {
        "s"
    }
}

/// Group a non-negative integer into thousands with `,` separators.
pub(super) fn group_digits(n: i64) -> String {
    let s = n.max(0).to_string();
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(*b as char);
    }
    out
}

/// Package-id prefixes as one line, `None` when there are none.
pub(super) fn id_prefix_list(prefixes: &[String]) -> String {
    if prefixes.is_empty() {
        "None".to_string()
    } else {
        prefixes.join(", ")
    }
}

/// When the scheduled cleanup runs next, as "2023-11-14 22:27 UTC (in 14
/// min)", with the minutes until then; `None` when nothing is scheduled.
pub(super) fn next_cleanup(
    rules: &crate::config::RetentionConfig,
    next_run: Option<jiff::Timestamp>,
    now: jiff::Timestamp,
) -> Option<(String, u64)> {
    let scheduled = rules.enabled && rules.interval_hours > 0;
    next_run.filter(|_| scheduled).map(|at| {
        let minutes = ((at.as_second() - now.as_second()).max(0) as u64).div_ceil(60);
        let soon = if minutes < 120 {
            format!("in {minutes} min")
        } else {
            format!("in {} h", minutes / 60)
        };
        (
            format!("{} UTC ({soon})", at.strftime("%Y-%m-%d %H:%M")),
            minutes,
        )
    })
}

/// The retention rules as rows, in the same words on the settings and the
/// retention page: one name for the cleanup (not "sweep" here and "prune"
/// there), and On/Off throughout. `next` is when the scheduled cleanup runs
/// next ([`next_cleanup`]), for a page that does not say it elsewhere.
pub(super) fn retention_rules(
    rules: &crate::config::RetentionConfig,
    next: Option<&str>,
) -> String {
    let on_off = |b: bool| if b { "On" } else { "Off" };
    let limit = |n: Option<usize>| match n {
        Some(n) => format!("{n} per package"),
        None => "No limit".to_string(),
    };
    let mut rows = String::from("<div class=\"kv wide\">");
    rows.push_str(&kv("Retention", on_off(rules.enabled)));
    rows.push_str(&kv(
        "Newest stable versions kept",
        &limit(rules.keep_latest_stable),
    ));
    rows.push_str(&kv(
        "Newest pre-release versions kept",
        &limit(rules.keep_latest_prerelease),
    ));
    rows.push_str(&kv(
        "Maximum age",
        &match rules.max_age_days {
            Some(d) => format!("{d} day{}", plural(d as i64)),
            None => "No limit".to_string(),
        },
    ));
    rows.push_str(&kv(
        "Ids never cleaned up",
        &id_prefix_list(&rules.exclude_id_prefixes),
    ));
    let scheduled = rules.enabled && rules.interval_hours > 0;
    rows.push_str(&kv(
        "Scheduled cleanup",
        &match (next, scheduled) {
            (_, false) => "Off".to_string(),
            (Some(when), true) => format!("Every {} h; the next at {when}", rules.interval_hours),
            (None, true) => format!("Every {} h", rules.interval_hours),
        },
    ));
    rows.push_str(&kv(
        "Cleanup after each push",
        on_off(rules.enabled && rules.prune_on_push),
    ));
    rows.push_str("</div>");
    rows
}

/// A key/value row with an escaped text value.
pub(super) fn kv(label: &str, value: &str) -> String {
    kv_html(label, &escape_html(value))
}

/// A key/value row whose value is already trusted HTML.
pub(super) fn kv_html(label: &str, value_html: &str) -> String {
    format!("<div><b>{}</b>{}</div>", escape_html(label), value_html)
}

pub(super) fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut t: String = s.chars().take(max).collect();
        t.push('\u{2026}');
        t
    }
}

pub(super) fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut size = bytes as f64;
    let mut unit = 0;
    while size >= 1024.0 && unit < UNITS.len() - 1 {
        size /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{size:.1} {}", UNITS[unit])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_digits_inserts_separators() {
        assert_eq!(group_digits(0), "0");
        assert_eq!(group_digits(42), "42");
        assert_eq!(group_digits(1234), "1,234");
        assert_eq!(group_digits(1234567), "1,234,567");
    }

    #[test]
    fn human_size_scales() {
        assert_eq!(human_size(512), "512 B");
        assert_eq!(human_size(1024), "1.0 KB");
        assert_eq!(human_size(25 * 1024 * 1024 * 1024), "25.0 GB");
    }
}
