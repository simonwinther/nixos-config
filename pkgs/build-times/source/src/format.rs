//! Text forms of durations, changes, bars and times.

use crate::history::Timestamp;
use chrono::{DateTime, Local, TimeZone, Utc};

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

/// A size such as `512 B`, `14 KiB` or `3.2 MiB`.
pub fn bytes(n: u64) -> String {
    match n {
        0..1024 => format!("{n} B"),
        1024..1_048_576 => format!("{} KiB", n / 1024),
        _ => format!("{:.1} MiB", n as f64 / 1_048_576.0),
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
    fn sizes() {
        assert_eq!(bytes(512), "512 B");
        assert_eq!(bytes(14 * 1024 + 3), "14 KiB");
        assert_eq!(bytes(3_355_443), "3.2 MiB");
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
