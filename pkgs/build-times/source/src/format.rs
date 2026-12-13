//! Text forms of durations, changes, bars and times.

use crate::history::Timestamp;
use chrono::{DateTime, Local, NaiveDate, TimeZone, Utc};

/// Whole seconds, minutes and seconds, or hours and minutes. Fractions are
/// truncated, so a median of 333.5 s reads 5m 33s.
pub fn duration(seconds: f64) -> String {
    if !seconds.is_finite() {
        return "—".into();
    }
    let s = seconds.max(0.0) as u64;
    match s {
        0..60 => format!("{s}s"),
        60..3600 => format!("{}m {:02}s", s / 60, s % 60),
        _ => format!("{}h {:02}m", s / 3600, s % 3600 / 60),
    }
}

pub fn optional_duration(seconds: Option<f64>) -> String {
    seconds.map_or_else(|| "—".into(), duration)
}

/// A difference in seconds with an explicit sign, using a true minus sign.
pub fn signed_duration(delta: f64) -> String {
    if !delta.is_finite() {
        return "—".into();
    }
    let sign = if delta < -0.5 {
        "−"
    } else if delta > 0.5 {
        "+"
    } else {
        "±"
    };
    format!("{sign}{}", duration(delta.abs()))
}

/// A relative change such as `+12%` or `−3%`.
pub fn change(ratio: f64) -> String {
    if !ratio.is_finite() {
        return "—".into();
    }
    let percent = (ratio * 100.0).round();
    if percent == 0.0 {
        "±0%".into()
    } else if percent > 0.0 {
        format!("+{percent:.0}%")
    } else {
        format!("−{:.0}%", -percent)
    }
}

/// A monthly trend in words: `12% slower per 30 days`, or `steady`.
pub fn trend(per_30_days: f64) -> String {
    if per_30_days.abs() < 0.05 {
        return "steady".into();
    }
    let percent = (per_30_days.abs() * 100.0).round();
    let direction = if per_30_days > 0.0 {
        "slower"
    } else {
        "faster"
    };
    format!("{percent:.0}% {direction} per 30 days")
}

/// Compact axis labels: `30s`, `5m`, `1h`, `1h30`.
pub fn axis_duration(seconds: f64) -> String {
    let s = seconds.round().max(0.0) as u64;
    match s {
        0 => "0".into(),
        1..60 => format!("{s}s"),
        60..3600 if s.is_multiple_of(60) => format!("{}m", s / 60),
        60..3600 => format!("{}m{:02}", s / 60, s % 60),
        _ if s.is_multiple_of(3600) => format!("{}h", s / 3600),
        _ => format!("{}h{:02}", s / 3600, s % 3600 / 60),
    }
}

/// At most four characters: `45s`, `6m13`, `31m`, `1h03`, `12h`.
pub fn compact(seconds: f64) -> String {
    let s = seconds.round().max(0.0) as u64;
    match s {
        0..60 => format!("{s}s"),
        60..600 => format!("{}m{:02}", s / 60, s % 60),
        600..3600 => format!("{}m", (s + 30) / 60),
        3600..36_000 => format!("{}h{:02}", s / 3600, s % 3600 / 60),
        _ => format!("{}h", (s + 1800) / 3600),
    }
}

/// A size such as `512 B`, `14 KiB`, `3.2 MiB` or `7.2 GiB`.
pub fn bytes(n: u64) -> String {
    match n {
        0..1024 => format!("{n} B"),
        1024..1_048_576 => format!("{} KiB", n / 1024),
        1_048_576..1_073_741_824 => format!("{:.1} MiB", n as f64 / 1_048_576.0),
        _ => format!("{:.1} GiB", n as f64 / 1_073_741_824.0),
    }
}

pub fn ordinal(n: u32) -> String {
    let suffix = match (n % 10, n % 100) {
        (_, 11..=13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    };
    format!("{n}{suffix}")
}

const EIGHTHS: [char; 7] = ['▏', '▎', '▍', '▌', '▋', '▊', '▉'];

/// A horizontal bar `value / longest` of `width` cells, with eighth-cell
/// resolution from partial block characters.
pub fn bar(value: f64, longest: f64, width: usize) -> String {
    if longest <= 0.0 || !value.is_finite() || value <= 0.0 {
        return String::new();
    }
    let eighths = ((value / longest).min(1.0) * width as f64 * 8.0).round() as usize;
    let mut out = String::with_capacity(eighths / 8 * 3 + 3);
    out.extend(std::iter::repeat_n('█', eighths / 8));
    if !eighths.is_multiple_of(8) {
        out.push(EIGHTHS[eighths % 8 - 1]);
    }
    out
}

const LEVELS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];

/// One character per value, scaled between the smallest and largest.
pub fn sparkline(values: &[f64]) -> String {
    let (low, high) = values
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
            (lo.min(*v), hi.max(*v))
        });
    values
        .iter()
        .map(|v| {
            if high > low {
                LEVELS[(((v - low) / (high - low)) * 7.0).round() as usize]
            } else {
                LEVELS[3]
            }
        })
        .collect()
}

pub fn local(started: Timestamp) -> DateTime<Local> {
    Utc.timestamp_opt(started, 0)
        .single()
        .unwrap_or_default()
        .with_timezone(&Local)
}

pub fn time(started: Timestamp, pattern: &str) -> String {
    local(started).format(pattern).to_string()
}

/// A strftime pattern parsed once, for formatting many rows.
pub struct Pattern(Vec<chrono::format::Item<'static>>);

impl Pattern {
    pub fn new(pattern: &'static str) -> Self {
        Self(chrono::format::StrftimeItems::new(pattern).collect())
    }

    pub fn local(&self, at: Timestamp) -> impl std::fmt::Display + '_ {
        local(at).format_with_items(self.0.iter())
    }

    pub fn utc(&self, at: Timestamp) -> impl std::fmt::Display + '_ {
        Utc.timestamp_opt(at, 0)
            .single()
            .unwrap_or_default()
            .format_with_items(self.0.iter())
    }
}

/// The instant a local date begins; a midnight skipped by a DST change
/// resolves to the earliest valid time after it.
pub fn local_midnight(date: NaiveDate) -> Timestamp {
    let midnight = date.and_hms_opt(0, 0, 0).unwrap_or_default();
    (0..4)
        .find_map(|hour| {
            Local
                .from_local_datetime(&(midnight + chrono::Duration::hours(hour)))
                .earliest()
        })
        .map_or_else(|| midnight.and_utc().timestamp(), |t| t.timestamp())
}

/// How long ago `then` was: `just now`, `5m ago`, `3h ago`, `2d ago`, `7w ago`.
pub fn ago(then: Timestamp, now: Timestamp) -> String {
    let seconds = now - then;
    match seconds {
        ..60 => "just now".into(),
        60..3600 => format!("{}m ago", seconds / 60),
        3600..86_400 => format!("{}h ago", seconds / 3600),
        86_400..1_209_600 => format!("{}d ago", seconds / 86_400),
        _ => format!("{}w ago", seconds / 604_800),
    }
}

/// Reads `90`, `45s`, `5m`, `2m30s`, `5m30`, `1h`, `1h30` and `1h30m` as seconds.
pub fn parse_duration(text: &str) -> Option<u64> {
    let mut total: u64 = 0;
    let mut number: Option<u64> = None;
    // The unit a bare trailing number takes: seconds, or the next smaller one.
    let mut implied = 1;
    for c in text.chars() {
        if let Some(digit) = c.to_digit(10) {
            number = Some(
                number
                    .unwrap_or(0)
                    .checked_mul(10)?
                    .checked_add(u64::from(digit))?,
            );
            continue;
        }
        let unit = match c {
            'h' => 3600,
            'm' => 60,
            's' => 1,
            _ => return None,
        };
        total = total.checked_add(number.take()?.checked_mul(unit)?)?;
        implied = (unit / 60).max(1);
    }
    match number {
        Some(n) => total.checked_add(n.checked_mul(implied)?),
        None if text.is_empty() => None,
        None => Some(total),
    }
}

/// A p-value as people read them: `p < 0.001`, `p = 0.03`, `p = 0.41`.
pub fn p_value(p: f64) -> String {
    if !p.is_finite() {
        "—".into()
    } else if p < 0.001 {
        "p < 0.001".into()
    } else if p < 0.01 {
        format!("p = {p:.3}")
    } else {
        format!("p = {p:.2}")
    }
}

/// `1 rebuild`, `3 rebuilds`.
pub fn count(n: usize, noun: &str) -> String {
    format!("{n} {noun}{}", if n == 1 { "" } else { "s" })
}

/// The first characters of a hash, enough to recognise it.
pub fn short_hash(hash: &str) -> &str {
    &hash[..hash.len().min(10)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_truncate_to_whole_units() {
        assert_eq!(duration(45.0), "45s");
        assert_eq!(duration(622.0), "10m 22s");
        assert_eq!(duration(333.5), "5m 33s");
        assert_eq!(duration(3725.0), "1h 02m");
        assert_eq!(duration(-3.0), "0s");
        assert_eq!(duration(f64::NAN), "—");
        assert_eq!(optional_duration(None), "—");
    }

    #[test]
    fn signed_values() {
        assert_eq!(signed_duration(62.0), "+1m 02s");
        assert_eq!(signed_duration(-8.0), "−8s");
        assert_eq!(signed_duration(0.2), "±0s");
        assert_eq!(change(0.124), "+12%");
        assert_eq!(change(-0.5), "−50%");
        assert_eq!(change(0.001), "±0%");
        assert_eq!(trend(0.124), "12% slower per 30 days");
        assert_eq!(trend(-0.3), "30% faster per 30 days");
        assert_eq!(trend(0.01), "steady");
    }

    #[test]
    fn axis_labels_and_ordinals() {
        assert_eq!(axis_duration(0.0), "0");
        assert_eq!(axis_duration(30.0), "30s");
        assert_eq!(axis_duration(300.0), "5m");
        assert_eq!(axis_duration(90.0), "1m30");
        assert_eq!(axis_duration(5400.0), "1h30");
        assert_eq!(axis_duration(7200.0), "2h");
        assert_eq!(
            [1, 2, 3, 4, 11, 12, 13, 21, 22, 101, 111].map(ordinal),
            [
                "1st", "2nd", "3rd", "4th", "11th", "12th", "13th", "21st", "22nd", "101st",
                "111th"
            ]
        );
    }

    #[test]
    fn compact_durations_fit_four_columns() {
        for (seconds, text) in [
            (45.0, "45s"),
            (373.0, "6m13"),
            (1890.0, "32m"),
            (3780.0, "1h03"),
            (43_000.0, "12h"),
        ] {
            assert_eq!(compact(seconds), text);
            assert!(compact(seconds).chars().count() <= 4);
        }
    }

    #[test]
    fn parsed_patterns_match_one_off_formatting() {
        let pattern = Pattern::new("%a %d %b  %H:%M");
        assert_eq!(
            pattern.local(1_700_000_000).to_string(),
            time(1_700_000_000, "%a %d %b  %H:%M")
        );
        assert_eq!(
            Pattern::new("%Y-%m-%dT%H:%M:%SZ").utc(0).to_string(),
            "1970-01-01T00:00:00Z"
        );
    }

    #[test]
    fn sizes() {
        assert_eq!(bytes(512), "512 B");
        assert_eq!(bytes(14 * 1024 + 3), "14 KiB");
        assert_eq!(bytes(3_355_443), "3.2 MiB");
        assert_eq!(bytes(7_730_941_133), "7.2 GiB");
    }

    #[test]
    fn parses_durations_people_type() {
        for (text, seconds) in [
            ("90", 90),
            ("45s", 45),
            ("5m", 300),
            ("2m30s", 150),
            ("5m30", 330),
            ("1h", 3600),
            ("1h30", 5400),
            ("1h30m", 5400),
        ] {
            assert_eq!(parse_duration(text), Some(seconds), "{text}");
        }
        for text in ["", "m", "5x", "1.5h", "99999999999999999999"] {
            assert_eq!(parse_duration(text), None, "{text}");
        }
    }

    #[test]
    fn relative_times_counts_and_p_values() {
        assert_eq!(ago(100, 130), "just now");
        assert_eq!(ago(0, 7200), "2h ago");
        assert_eq!(ago(0, 3 * 86_400), "3d ago");
        assert_eq!(ago(0, 30 * 86_400), "4w ago");
        assert_eq!(count(1, "rebuild"), "1 rebuild");
        assert_eq!(count(2, "rebuild"), "2 rebuilds");
        assert_eq!(p_value(0.0004), "p < 0.001");
        assert_eq!(p_value(0.0042), "p = 0.004");
        assert_eq!(p_value(0.412), "p = 0.41");
        assert_eq!(short_hash("4ce555e50409fa41"), "4ce555e504");
        assert_eq!(short_hash("abc"), "abc");
    }

    #[test]
    fn bars_have_eighth_resolution() {
        assert_eq!(bar(10.0, 10.0, 4), "████");
        assert_eq!(bar(5.0, 10.0, 3), "█▌");
        assert_eq!(bar(20.0, 10.0, 2), "██");
        assert_eq!(bar(0.0, 10.0, 4), "");
        assert_eq!(bar(1.0, 0.0, 4), "");
    }

    #[test]
    fn sparkline_spans_the_range() {
        assert_eq!(sparkline(&[1.0, 2.0, 3.0]), "▁▅█");
        assert_eq!(sparkline(&[4.0, 4.0]), "▄▄");
        assert_eq!(sparkline(&[]), "");
    }
}
