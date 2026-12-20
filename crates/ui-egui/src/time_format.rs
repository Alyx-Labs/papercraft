//! Cross-platform local date/time formatting for Library cards and active notebook tabs.

const MONTH_ABBRS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// Formats civil `(year, month, day, hour, minute)` as e.g. `Dec 19, 2026 at 10:41 PM`.
#[must_use]
pub(crate) fn format_civil_date_time(
    year: i32,
    month: u8,
    day: u8,
    hour: u8,
    minute: u8,
) -> String {
    let month_idx = usize::from(month.clamp(1, 12) - 1);
    let mon = MONTH_ABBRS[month_idx];
    let safe_day = day.clamp(1, 31);
    let safe_hour = hour.min(23);
    let safe_min = minute.min(59);
    let (hour12, meridiem) = match safe_hour {
        0 => (12, "AM"),
        1..=11 => (safe_hour, "AM"),
        12 => (12, "PM"),
        _ => (safe_hour - 12, "PM"),
    };
    format!("{mon} {safe_day}, {year} at {hour12}:{safe_min:02} {meridiem}")
}

/// Converts a UNIX millisecond timestamp to UTC civil `(year, month, day, hour, minute)`.
#[must_use]
fn civil_from_unix_ms_utc(unix_ms: i64) -> Option<(i32, u8, u8, u8, u8)> {
    let total_secs = unix_ms.div_euclid(1000);
    let days = total_secs.div_euclid(86_400);
    let secs_of_day = total_secs.rem_euclid(86_400);
    let hour = u8::try_from(secs_of_day.div_euclid(3600)).ok()?;
    let minute = u8::try_from(secs_of_day.rem_euclid(3600).div_euclid(60)).ok()?;

    // Howard Hinnant's civil-from-days algorithm using pure integer arithmetic.
    let z = days.checked_add(719_468)?;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = i32::try_from(y + i64::from(m <= 2)).ok()?;
    let month = u8::try_from(m).ok()?;
    let day = u8::try_from(d).ok()?;
    Some((year, month, day, hour, minute))
}

#[cfg(not(target_arch = "wasm32"))]
fn local_civil_datetime(unix_ms: i64) -> Option<(i32, u8, u8, u8, u8)> {
    let ts = jiff::Timestamp::from_millisecond(unix_ms).ok()?;
    let zoned = ts.to_zoned(jiff::tz::TimeZone::system());
    let year = i32::from(zoned.year());
    let month = u8::try_from(zoned.month()).ok()?.clamp(1, 12);
    let day = u8::try_from(zoned.day()).ok()?.clamp(1, 31);
    let hour = u8::try_from(zoned.hour()).ok()?.min(23);
    let minute = u8::try_from(zoned.minute()).ok()?.min(59);
    Some((year, month, day, hour, minute))
}

#[cfg(target_arch = "wasm32")]
fn local_civil_datetime(unix_ms: i64) -> Option<(i32, u8, u8, u8, u8)> {
    papercraft_sync_protocol::local_civil_datetime_wasm(unix_ms)
}

/// Formats the notebook's local last-edited timestamp (`updated_at_ms`, falling back to `created_at_ms`).
/// Returns `None` when both timestamps are missing/non-positive so legacy documents never show 1970.
#[must_use]
pub(crate) fn format_edited_date_time(updated_at_ms: i64, created_at_ms: i64) -> Option<String> {
    let ts_ms = if updated_at_ms > 0 {
        updated_at_ms
    } else {
        created_at_ms
    };
    if ts_ms <= 0 {
        return None;
    }
    let (year, month, day, hour, minute) =
        local_civil_datetime(ts_ms).or_else(|| civil_from_unix_ms_utc(ts_ms))?;
    Some(format_civil_date_time(year, month, day, hour, minute))
}

/// Formats a concise relative last-edit string (`Just now`, `1 day ago`, `Not edited yet`, etc.).
#[must_use]
pub(crate) fn format_relative_last_edit(
    updated_at_ms: i64,
    created_at_ms: i64,
    now_ms: i64,
) -> String {
    let ts_ms = if updated_at_ms > 0 {
        updated_at_ms
    } else {
        created_at_ms
    };
    if ts_ms <= 0 {
        return "Not edited yet".to_string();
    }
    let elapsed_s = now_ms.saturating_sub(ts_ms).max(0) / 1000;
    if elapsed_s < 60 {
        "Just now".to_string()
    } else if elapsed_s < 3600 {
        let mins = elapsed_s / 60;
        if mins == 1 {
            "1 min ago".to_string()
        } else {
            format!("{mins} mins ago")
        }
    } else if elapsed_s < 86_400 {
        let hours = elapsed_s / 3600;
        if hours == 1 {
            "1 hour ago".to_string()
        } else {
            format!("{hours} hours ago")
        }
    } else if elapsed_s < 86_400 * 30 {
        let days = elapsed_s / 86_400;
        if days == 1 {
            "1 day ago".to_string()
        } else {
            format!("{days} days ago")
        }
    } else if elapsed_s < 86_400 * 365 {
        let months = elapsed_s / (86_400 * 30);
        if months == 1 {
            "1 month ago".to_string()
        } else {
            format!("{months} months ago")
        }
    } else {
        let years = elapsed_s / (86_400 * 365);
        if years == 1 {
            "1 year ago".to_string()
        } else {
            format!("{years} years ago")
        }
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn civil_date_time_formats_12_hour_clocks_and_clamps_bounds() {
        assert_eq!(
            format_civil_date_time(2026, 12, 19, 22, 41),
            "Dec 19, 2026 at 10:41 PM"
        );
        assert_eq!(
            format_civil_date_time(2026, 1, 5, 0, 7),
            "Jan 5, 2026 at 12:07 AM"
        );
        assert_eq!(
            format_civil_date_time(2026, 6, 1, 12, 0),
            "Jun 1, 2026 at 12:00 PM"
        );
        assert_eq!(
            format_civil_date_time(2026, 0, 99, 25, 90),
            "Jan 31, 2026 at 11:59 PM"
        );
    }

    #[test]
    fn civil_from_unix_ms_utc_matches_known_dates() {
        assert_eq!(civil_from_unix_ms_utc(0), Some((1970, 1, 1, 0, 0)));
        // 2024-02-29 15:30:00 UTC (leap day)
        assert_eq!(
            civil_from_unix_ms_utc(1_709_220_600_000),
            Some((2024, 2, 29, 15, 30))
        );
        // 2026-12-19 22:41:00 UTC
        assert_eq!(
            civil_from_unix_ms_utc(1_797_720_060_000),
            Some((2026, 12, 19, 22, 41))
        );
    }

    #[test]
    fn edited_date_time_falls_back_to_created_and_skips_zero() {
        assert_eq!(format_edited_date_time(0, 0), None);
        assert_eq!(format_edited_date_time(-10, -20), None);
        let from_updated =
            format_edited_date_time(1_797_720_060_000, 1_700_000_000_000).expect("valid timestamp");
        let from_created = format_edited_date_time(0, 1_797_720_060_000).expect("valid fallback");
        assert_eq!(from_updated, from_created);
        assert!(from_updated.contains(" at "));
        assert!(from_updated.ends_with(" AM") || from_updated.ends_with(" PM"));
    }

    #[test]
    fn relative_last_edit_handles_all_ranges_and_zero() {
        let now = 1_800_000_000_000;
        assert_eq!(format_relative_last_edit(0, 0, now), "Not edited yet");
        assert_eq!(format_relative_last_edit(now + 5000, 0, now), "Just now");
        assert_eq!(format_relative_last_edit(now - 30_000, 0, now), "Just now");
        assert_eq!(format_relative_last_edit(now - 60_000, 0, now), "1 min ago");
        assert_eq!(
            format_relative_last_edit(now - 5 * 60_000, 0, now),
            "5 mins ago"
        );
        assert_eq!(
            format_relative_last_edit(now - 3_600_000, 0, now),
            "1 hour ago"
        );
        assert_eq!(
            format_relative_last_edit(now - 4 * 3_600_000, 0, now),
            "4 hours ago"
        );
        assert_eq!(
            format_relative_last_edit(now - 86_400_000, 0, now),
            "1 day ago"
        );
        assert_eq!(
            format_relative_last_edit(now - 3 * 86_400_000, 0, now),
            "3 days ago"
        );
        assert_eq!(
            format_relative_last_edit(now - 30 * 86_400_000, 0, now),
            "1 month ago"
        );
        assert_eq!(
            format_relative_last_edit(now - 65 * 86_400_000, 0, now),
            "2 months ago"
        );
        assert_eq!(
            format_relative_last_edit(now - 400 * 86_400_000, 0, now),
            "1 year ago"
        );
        assert_eq!(
            format_relative_last_edit(now - 800 * 86_400_000, 0, now),
            "2 years ago"
        );
    }
}
