//! Stable UTC timestamps for session metadata and catalog sorting.

use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// RFC 3339 UTC (`YYYY-MM-DDTHH:MM:SSZ`) from `SystemTime`.
pub fn format_system_time_utc(t: SystemTime) -> String {
    let d = t.duration_since(UNIX_EPOCH).unwrap_or(Duration::ZERO);
    format_unix_secs_utc(d.as_secs())
}

/// File `modified()` as RFC 3339, if available.
pub fn format_path_mtime_utc(path: &Path) -> Option<String> {
    path.metadata()
        .ok()
        .and_then(|m| m.modified().ok())
        .map(format_system_time_utc)
}

/// Normalize provider-specific timestamps to RFC 3339 UTC for display and sort.
pub fn normalize_session_updated_at(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if looks_like_rfc3339(trimmed) {
        return trimmed.to_string();
    }
    if let Some(t) = parse_legacy_system_time_debug(trimmed) {
        return format_system_time_utc(t);
    }
    if let Ok(n) = trimmed.parse::<u64>() {
        let secs = if n > 1_000_000_000_000 {
            n / 1000
        } else {
            n
        };
        return format_unix_secs_utc(secs);
    }
    if let Ok(n) = trimmed.parse::<i64>()
        && n > 0 {
            let u = n as u64;
            let secs = if u > 1_000_000_000_000 { u / 1000 } else { u };
            return format_unix_secs_utc(secs);
        }
    trimmed.to_string()
}

/// Sort key: larger = newer. Unknown timestamps sort last.
pub fn updated_at_sort_key(raw: Option<&str>) -> u64 {
    let Some(s) = raw.map(str::trim).filter(|t| !t.is_empty()) else {
        return 0;
    };
    if let Ok(n) = s.parse::<u64>() {
        return if n > 1_000_000_000_000 { n / 1000 } else { n };
    }
    if let Some(t) = parse_legacy_system_time_debug(s) {
        return t
            .duration_since(UNIX_EPOCH)
            .unwrap_or(Duration::ZERO)
            .as_secs();
    }
    if let Some(secs) = parse_rfc3339_to_unix_secs(s) {
        return secs;
    }
    if let Ok(n) = s.parse::<i64>()
        && n > 0 {
            let u = n as u64;
            return if u > 1_000_000_000_000 { u / 1000 } else { u };
        }
    0
}

fn looks_like_rfc3339(s: &str) -> bool {
    s.len() >= 20 && s.contains('T') && s.ends_with('Z')
}

fn parse_legacy_system_time_debug(s: &str) -> Option<SystemTime> {
    let after = s.split("tv_sec:").nth(1)?;
    let sec_str: String = after
        .chars()
        .skip_while(|c| c.is_whitespace())
        .take_while(|c| c.is_ascii_digit())
        .collect();
    let secs: u64 = sec_str.parse().ok()?;
    Some(UNIX_EPOCH + Duration::from_secs(secs))
}

/// Minimal RFC 3339 UTC parser (subset produced by `format_unix_secs_utc`).
fn parse_rfc3339_to_unix_secs(s: &str) -> Option<u64> {
    if s.len() < 20 || !s.ends_with('Z') {
        return None;
    }
    let date = s.as_bytes();
    if date[4] != b'-' || date[7] != b'-' || date[10] != b'T' || date[13] != b':' || date[16] != b':' {
        return None;
    }
    let y = parse_digits3(&date[0..4])?;
    let mo = parse_digits3(&date[5..7])?;
    let d = parse_digits3(&date[8..10])?;
    let h = parse_digits3(&date[11..13])?;
    let mi = parse_digits3(&date[14..16])?;
    let se = parse_digits3(&date[17..19])?;
    Some(unix_from_utc_ymdhms(y, mo, d, h, mi, se))
}

fn parse_digits3(bytes: &[u8]) -> Option<u32> {
    if bytes.len() != 2 && bytes.len() != 4 {
        return None;
    }
    let mut n = 0u32;
    for &b in bytes {
        if !b.is_ascii_digit() {
            return None;
        }
        n = n * 10 + (b - b'0') as u32;
    }
    Some(n)
}

fn format_unix_secs_utc(secs: u64) -> String {
    let (y, mo, d, h, mi, s) = utc_ymdhms_from_unix(secs);
    format!("{y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}Z")
}

fn utc_ymdhms_from_unix(mut secs: u64) -> (u32, u32, u32, u32, u32, u32) {
    let s = (secs % 60) as u32;
    secs /= 60;
    let mi = (secs % 60) as u32;
    secs /= 60;
    let h = (secs % 24) as u32;
    let mut days = secs / 24;

    let mut y = 1970u32;
    loop {
        let days_in_year = if is_leap(y) { 366 } else { 365 };
        if days < days_in_year {
            break;
        }
        days -= days_in_year;
        y += 1;
    }
    let leap = is_leap(y);
    let months = if leap {
        [31, 29, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31]
    } else {
        [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31]
    };
    let mut mo = 1u32;
    for &md in &months {
        if days < md {
            break;
        }
        days -= md;
        mo += 1;
    }
    let d = (days + 1) as u32;
    (y, mo, d, h, mi, s)
}

fn unix_from_utc_ymdhms(y: u32, mo: u32, d: u32, h: u32, mi: u32, s: u32) -> u64 {
    let mut days = 0u64;
    for year in 1970..y {
        days += if is_leap(year) { 366 } else { 365 };
    }
    let months = if is_leap(y) {
        [31, 29, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31]
    } else {
        [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31]
    };
    for m in 1..mo {
        days += months[(m - 1) as usize] as u64;
    }
    days += (d - 1) as u64;
    days * 86_400 + h as u64 * 3600 + mi as u64 * 60 + s as u64
}

fn is_leap(y: u32) -> bool {
    (y.is_multiple_of(4) && !y.is_multiple_of(100)) || y.is_multiple_of(400)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::UNIX_EPOCH;

    #[test]
    fn epoch_formats_to_rfc3339() {
        let t = UNIX_EPOCH + Duration::from_secs(1_704_067_200); // 2024-01-01T00:00:00Z
        assert_eq!(format_system_time_utc(t), "2024-01-01T00:00:00Z");
    }

    #[test]
    fn round_trip_sort_key() {
        let iso = "2024-06-15T12:30:45Z";
        let key = updated_at_sort_key(Some(iso));
        assert_eq!(key, parse_rfc3339_to_unix_secs(iso).unwrap());
    }

    #[test]
    fn legacy_debug_system_time_parses() {
        let raw = "SystemTime { tv_sec: 1704067200, tv_nsec: 0 }";
        let norm = normalize_session_updated_at(raw);
        assert_eq!(norm, "2024-01-01T00:00:00Z");
    }

    #[test]
    fn millis_epoch_normalizes() {
        assert_eq!(
            normalize_session_updated_at("1704067200000"),
            "2024-01-01T00:00:00Z"
        );
    }
}