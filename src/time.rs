//! Points in time, as `jiff::Timestamp`, and the text forms they take.
//!
//! The database stores times as RFC 3339 text and compares them as strings in
//! SQL (`expires < ?`, `added >= ?`), so the format written must not change
//! from one release to the next: rows written by an older release sit next to
//! new ones. [`rfc3339`] writes exactly what chrono's `to_rfc3339()` wrote
//! before (a `+00:00` offset, the fraction in 0, 3, 6 or 9 digits), which
//! orders correctly against itself as text. `Z` would not: it sorts after
//! every digit and `.`, so a new `…:00Z` would compare later than an old
//! `…:00.5+00:00`.

pub use jiff::{SignedDuration, Timestamp};

/// `t.to_rfc3339()` for [`rfc3339`], as chrono spelled it.
pub trait ToRfc3339 {
    fn to_rfc3339(&self) -> String;
}

impl ToRfc3339 for Timestamp {
    fn to_rfc3339(&self) -> String {
        rfc3339(*self)
    }
}

/// The current time.
pub fn now() -> Timestamp {
    Timestamp::now()
}

/// `2026-12-10T14:18:39.123+00:00`: the form the database stores.
pub fn rfc3339(t: Timestamp) -> String {
    let mut s = t.strftime("%Y-%m-%dT%H:%M:%S").to_string();
    push_fraction(&mut s, t.subsec_nanosecond());
    s.push_str("+00:00");
    s
}

/// `2026-12-10T14:18:39Z`: whole seconds, for logs and reports.
pub fn rfc3339_secs(t: Timestamp) -> String {
    t.strftime("%Y-%m-%dT%H:%M:%SZ").to_string()
}

/// `2026-12-10T14:18:39.123Z`: milliseconds, as NuGet's `published` has it.
pub fn rfc3339_millis(t: Timestamp) -> String {
    let ms = t.subsec_nanosecond() / 1_000_000;
    format!("{}.{ms:03}Z", t.strftime("%Y-%m-%dT%H:%M:%S"))
}

/// Reads RFC 3339 with any offset (`Z`, `+00:00`, `+02:00`).
pub fn parse_rfc3339(raw: &str) -> Result<Timestamp, jiff::Error> {
    raw.parse()
}

/// `Thu, 10 Dec 2026 14:18:39 GMT`: an HTTP date (RFC 9110).
pub fn http_date(t: Timestamp) -> String {
    t.strftime("%a, %d %b %Y %H:%M:%S GMT").to_string()
}

/// The fraction as chrono's `SecondsFormat::AutoSi` wrote it: none for whole
/// seconds, otherwise 3, 6 or 9 digits, whichever is exact.
fn push_fraction(s: &mut String, nanos: i32) {
    use std::fmt::Write;
    let nanos = nanos.unsigned_abs();
    let _ = if nanos == 0 {
        Ok(())
    } else if nanos.is_multiple_of(1_000_000) {
        write!(s, ".{:03}", nanos / 1_000_000)
    } else if nanos.is_multiple_of(1_000) {
        write!(s, ".{:06}", nanos / 1_000)
    } else {
        write!(s, ".{nanos:09}")
    };
}

/// Serde for a [`Timestamp`] in the form chrono's serde wrote (`Z`, the
/// fraction in 0, 3, 6 or 9 digits), so files written before, such as a
/// backup's manifest, and files written now read the same. Reading accepts
/// any RFC 3339 offset.
pub mod serde_rfc3339 {
    use super::{push_fraction, Timestamp};
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(t: &Timestamp, s: S) -> Result<S::Ok, S::Error> {
        let mut text = t.strftime("%Y-%m-%dT%H:%M:%S").to_string();
        push_fraction(&mut text, t.subsec_nanosecond());
        text.push('Z');
        s.serialize_str(&text)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Timestamp, D::Error> {
        let raw = String::deserialize(d)?;
        raw.parse().map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(raw: &str) -> Timestamp {
        raw.parse().unwrap()
    }

    #[test]
    fn rfc3339_writes_what_chrono_wrote() {
        // chrono 0.4's `to_rfc3339()` for these instants.
        assert_eq!(
            rfc3339(at("2026-12-10T14:18:39Z")),
            "2026-12-10T14:18:39+00:00"
        );
        assert_eq!(
            rfc3339(at("2026-12-10T14:18:39.5Z")),
            "2026-12-10T14:18:39.500+00:00"
        );
        assert_eq!(
            rfc3339(at("2026-12-10T14:18:39.000123Z")),
            "2026-12-10T14:18:39.000123+00:00"
        );
        assert_eq!(
            rfc3339(at("2026-12-10T14:18:39.000000007Z")),
            "2026-12-10T14:18:39.000000007+00:00"
        );
    }

    #[test]
    fn rfc3339_orders_as_text_like_the_times() {
        let times = [
            "2026-12-10T14:18:39Z",
            "2026-12-10T14:18:39.000000007Z",
            "2026-12-10T14:18:39.000123Z",
            "2026-12-10T14:18:39.5Z",
            "2026-12-10T14:18:40Z",
        ];
        let text: Vec<String> = times.iter().map(|t| rfc3339(at(t))).collect();
        let mut sorted = text.clone();
        sorted.sort();
        assert_eq!(text, sorted);
    }

    #[test]
    fn other_forms() {
        let t = at("2026-12-10T14:18:39.123456Z");
        assert_eq!(rfc3339_secs(t), "2026-12-10T14:18:39Z");
        assert_eq!(rfc3339_millis(t), "2026-12-10T14:18:39.123Z");
        assert_eq!(
            rfc3339_millis(at("2026-12-10T14:18:39Z")),
            "2026-12-10T14:18:39.000Z"
        );
        assert_eq!(http_date(t), "Thu, 10 Dec 2026 14:18:39 GMT");
        assert_eq!(
            parse_rfc3339("2026-12-10T16:18:39+02:00").unwrap(),
            at("2026-12-10T14:18:39Z")
        );
    }

    #[test]
    fn serde_reads_and_writes_chronos_form() {
        #[derive(serde::Serialize, serde::Deserialize)]
        struct W {
            #[serde(with = "serde_rfc3339")]
            t: Timestamp,
        }
        let w: W = serde_json::from_str(r#"{"t":"2026-12-10T14:18:39.500Z"}"#).unwrap();
        assert_eq!(
            serde_json::to_string(&w).unwrap(),
            r#"{"t":"2026-12-10T14:18:39.500Z"}"#
        );
        let w: W = serde_json::from_str(r#"{"t":"2026-12-10T14:18:39+00:00"}"#).unwrap();
        assert_eq!(
            serde_json::to_string(&w).unwrap(),
            r#"{"t":"2026-12-10T14:18:39Z"}"#
        );
    }
}
