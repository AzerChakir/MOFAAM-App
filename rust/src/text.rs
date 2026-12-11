//! Small helpers for user-facing text.

/// Formats seconds as "1 h 05 min", "12 min" or "less than a minute".
pub fn format_duration(secs: u64) -> String {
    let mins = secs.div_ceil(60);
    match (mins / 60, mins % 60) {
        (0, 0) => "less than a minute".to_string(),
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m:02} min"),
    }
}

#[cfg(test)]
mod tests {
    use super::format_duration;

    #[test]
    fn formats_durations() {
        assert_eq!(format_duration(0), "less than a minute");
        assert_eq!(format_duration(59), "1 min");
        assert_eq!(format_duration(12 * 60), "12 min");
        assert_eq!(format_duration(3600), "1 h");
        assert_eq!(format_duration(3600 + 5 * 60), "1 h 05 min");
    }
}
