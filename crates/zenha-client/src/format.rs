//! Formatting helpers for local timestamps, day dividers, file sizes and server hosts.

use chrono::{DateTime, Datelike, FixedOffset, Local, NaiveDate};

pub fn local_utc_offset_minutes_at(unix_ms: u64) -> i32 {
    i64::try_from(unix_ms)
        .ok()
        .and_then(DateTime::from_timestamp_millis)
        .map_or_else(local_utc_offset_minutes_now, |utc| {
            utc.with_timezone(&Local).offset().local_minus_utc() / 60
        })
}

pub fn local_utc_offset_minutes_now() -> i32 {
    Local::now().offset().local_minus_utc() / 60
}

pub fn local_today() -> NaiveDate {
    Local::now().date_naive()
}

pub fn local_day_at(unix_ms: u64) -> Option<NaiveDate> {
    day_for_offset(unix_ms, local_utc_offset_minutes_at(unix_ms))
}

pub fn day_for_offset(unix_ms: u64, utc_offset_minutes: i32) -> Option<NaiveDate> {
    let millis = i64::try_from(unix_ms).ok()?;
    let utc = DateTime::from_timestamp_millis(millis)?;
    let offset_secs = utc_offset_minutes.checked_mul(60)?;
    let offset = FixedOffset::east_opt(offset_secs)?;
    Some(utc.with_timezone(&offset).date_naive())
}

pub fn format_day_divider(date: NaiveDate, today: NaiveDate) -> String {
    if date == today {
        "Hoje".to_owned()
    } else if today.pred_opt() == Some(date) {
        "Ontem".to_owned()
    } else if date.year() == today.year() {
        format!("{:02}/{:02}", date.day(), date.month())
    } else {
        format!("{:02}/{:02}/{:04}", date.day(), date.month(), date.year())
    }
}

pub fn format_local_hhmm(unix_ms: u64) -> String {
    format_hhmm(unix_ms, local_utc_offset_minutes_at(unix_ms))
}

pub fn format_local_last_used(unix_ms: Option<u64>) -> String {
    let Some(ms) = unix_ms else {
        return "Nunca".to_owned();
    };
    let offset = local_utc_offset_minutes_at(ms);
    let today = local_today();
    format_last_used(Some(ms), today, offset)
}

pub fn format_last_used(unix_ms: Option<u64>, today: NaiveDate, utc_offset_minutes: i32) -> String {
    let Some(ms) = unix_ms else {
        return "Nunca".to_owned();
    };
    let Some(day) = day_for_offset(ms, utc_offset_minutes) else {
        return "Nunca".to_owned();
    };
    let time = format_hhmm(ms, utc_offset_minutes);
    let label = format_day_divider(day, today);
    if label == "Hoje" || label == "Ontem" {
        format!("{} às {time}", label.to_lowercase())
    } else {
        format!("{label} às {time}")
    }
}

pub fn format_hhmm(unix_ms: u64, utc_offset_minutes: i32) -> String {
    let minutes = i64::try_from(unix_ms / 60_000).unwrap_or(0) + i64::from(utc_offset_minutes);
    let in_day = minutes.rem_euclid(24 * 60);
    format!("{:02}:{:02}", in_day / 60, in_day % 60)
}

pub fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 3] = ["KB", "MB", "GB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64 / 1024.0;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit]).replace('.', ",")
}

pub fn server_host(url: &str) -> &str {
    let trimmed = url.trim();
    let without_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(trimmed);
    without_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or(without_scheme)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_server_host_from_urls() {
        assert_eq!(
            server_host("https://voz.exemplo.com.br"),
            "voz.exemplo.com.br"
        );
        assert_eq!(
            server_host("https://voz.exemplo.com.br/token/"),
            "voz.exemplo.com.br"
        );
        assert_eq!(server_host("http://localhost:8080/api"), "localhost:8080");
        assert_eq!(
            server_host("  https://zenha.servidor.local/  "),
            "zenha.servidor.local"
        );
        assert_eq!(server_host("voz.exemplo.com.br/sala"), "voz.exemplo.com.br");
        assert_eq!(server_host(""), "");
    }

    #[test]
    fn formats_utc_and_offsets() {
        let ms = (13 * 60 + 5) * 60_000;
        assert_eq!(format_hhmm(ms, 0), "13:05");
        assert_eq!(format_hhmm(ms, -180), "10:05");
        assert_eq!(format_hhmm(ms, -240), "09:05");
        assert_eq!(format_hhmm(ms, -300), "08:05");
        assert_eq!(format_hhmm(ms, -120), "11:05");
    }

    #[test]
    fn formats_sizes_in_pt_br() {
        assert_eq!(format_size(0), "0 B");
        assert_eq!(format_size(512), "512 B");
        assert_eq!(format_size(1536), "1,5 KB");
        assert_eq!(format_size(2 * 1024 * 1024), "2,0 MB");
        assert_eq!(format_size(50 * 1024 * 1024), "50,0 MB");
        assert_eq!(format_size(3 * 1024 * 1024 * 1024), "3,0 GB");
    }

    #[test]
    fn wraps_around_midnight() {
        let ms = 60 * 60_000;
        assert_eq!(format_hhmm(ms, -180), "22:00");
        assert_eq!(format_hhmm(23 * 60 * 60_000, 120), "01:00");
    }

    #[test]
    fn local_offset_is_within_valid_timezone_range() {
        let now_offset = local_utc_offset_minutes_now();
        assert!((-12 * 60..=14 * 60).contains(&now_offset));
        let epoch_offset = local_utc_offset_minutes_at(0);
        assert!((-12 * 60..=14 * 60).contains(&epoch_offset));
        let overflow_offset = local_utc_offset_minutes_at(u64::MAX);
        assert_eq!(overflow_offset, now_offset);
    }

    #[test]
    fn computes_local_day_across_utc_offset_boundaries() {
        // 2026-12-13 01:30:00 UTC -> 2026-12-12 22:30:00 in UTC-3, 2026-12-13 01:30:00 in UTC
        let ms = 1_797_125_400_000;
        assert_eq!(day_for_offset(ms, 0), NaiveDate::from_ymd_opt(2026, 12, 13));
        assert_eq!(
            day_for_offset(ms, -180),
            NaiveDate::from_ymd_opt(2026, 12, 12)
        );
        assert_eq!(day_for_offset(u64::MAX, -180), None);
        assert_eq!(day_for_offset(ms, 24 * 60), None);
    }

    #[test]
    fn formats_day_dividers_for_today_yesterday_same_year_and_past_year() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 13).expect("valid test date");
        assert_eq!(format_day_divider(today, today), "Hoje");

        let yesterday = NaiveDate::from_ymd_opt(2026, 12, 12).expect("valid test date");
        assert_eq!(format_day_divider(yesterday, today), "Ontem");

        let earlier_same_year = NaiveDate::from_ymd_opt(2026, 12, 5).expect("valid test date");
        assert_eq!(format_day_divider(earlier_same_year, today), "05/12");

        let previous_year = NaiveDate::from_ymd_opt(2025, 12, 31).expect("valid test date");
        assert_eq!(format_day_divider(previous_year, today), "31/12/2025");

        let jan_one = NaiveDate::from_ymd_opt(2026, 1, 1).expect("valid test date");
        assert_eq!(format_day_divider(previous_year, jan_one), "Ontem");
    }
}
