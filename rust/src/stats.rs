//! Statistics for the app (R22): focus time and blocked attempts per day.
//! Only counts are kept, never visited addresses (N1).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DayStats {
    /// Local date, `YYYY-MM-DD`.
    pub date: String,
    /// Seconds of sessions started that day.
    pub focus_s: u64,
    /// Blocked attempts that day, in total and per blocklist name.
    pub blocked: u64,
    pub blocked_by_list: BTreeMap<String, u64>,
}

/// Days since 1970-01-01 in local time, for a Unix time and a UTC offset.
pub fn local_day(ts: i64, utc_offset_s: i64) -> i64 {
    (ts + utc_offset_s).div_euclid(86_400)
}

/// `YYYY-MM-DD` for a day number (proleptic Gregorian calendar).
pub fn date_string(day: i64) -> String {
    // Howard Hinnant's civil_from_days.
    let z = day + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// One row per day for the last `days` days, oldest first, ending today.
/// `sessions` are (started_at, elapsed seconds); `blocked` are
/// (ts, blocklist name, count).
pub fn build(
    days: u32,
    now: i64,
    utc_offset_s: i64,
    sessions: &[(i64, u64)],
    blocked: &[(i64, Option<String>, u64)],
) -> Vec<DayStats> {
    let today = local_day(now, utc_offset_s);
    let first = today - i64::from(days.max(1)) + 1;
    let mut out: Vec<DayStats> = (first..=today)
        .map(|d| DayStats {
            date: date_string(d),
            focus_s: 0,
            blocked: 0,
            blocked_by_list: BTreeMap::new(),
        })
        .collect();
    let slot = |ts: i64| {
        let d = local_day(ts, utc_offset_s);
        (first..=today).contains(&d).then(|| (d - first) as usize)
    };
    for (ts, elapsed) in sessions {
        if let Some(i) = slot(*ts) {
            out[i].focus_s += elapsed;
        }
    }
    for (ts, list, n) in blocked {
        if let Some(i) = slot(*ts) {
            out[i].blocked += n;
            *out[i]
                .blocked_by_list
                .entry(list.clone().unwrap_or_default())
                .or_insert(0) += n;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(date_string(0), "1970-01-01");
        assert_eq!(date_string(20_802), "2026-12-15");
        assert_eq!(date_string(11_016), "2000-02-29");
        assert_eq!(date_string(-1), "1969-12-31");
    }

    #[test]
    fn local_day_uses_offset() {
        // 2026-12-15 23:30 UTC is already the 16th in UTC+1.
        let ts = 20_802 * 86_400 + 23 * 3600 + 1800;
        assert_eq!(local_day(ts, 0), 20_802);
        assert_eq!(local_day(ts, 3600), 20_803);
    }

    #[test]
    fn builds_days_oldest_first() {
        let now = 20_802 * 86_400 + 12 * 3600;
        let yesterday = now - 86_400;
        let s = build(
            3,
            now,
            0,
            &[
                (now, 1500),
                (now, 300),
                (yesterday, 60),
                (now - 10 * 86_400, 999),
            ],
            &[
                (now, Some("Social".into()), 2),
                (now, Some("Adult".into()), 1),
                (yesterday, None, 4),
            ],
        );
        assert_eq!(s.len(), 3);
        assert_eq!(s[2].date, "2026-12-15");
        assert_eq!(s[2].focus_s, 1800);
        assert_eq!(s[2].blocked, 3);
        assert_eq!(s[2].blocked_by_list["Social"], 2);
        assert_eq!(s[1].focus_s, 60);
        assert_eq!(s[1].blocked, 4);
        assert_eq!(s[0].focus_s, 0);
    }
}
