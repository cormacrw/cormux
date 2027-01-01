//! The clock, in each form Cormux stores it.

use std::time::{SystemTime, UNIX_EPOCH};

pub fn unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

pub fn unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

/// A Unix-milliseconds time as `YYYY-MM-DDTHH:MM:SS.mmmZ`.
pub fn iso_at_ms(unix_ms: i64) -> String {
    let ms = unix_ms.max(0);
    let (date, time) = utc((ms / 1000) as u64);
    format!("{date}T{time}.{:03}Z", ms % 1000)
}

fn utc(unix_secs: u64) -> (String, String) {
    let rem = unix_secs % 86_400;
    let (year, month, day) = civil_from_days((unix_secs / 86_400) as i64);
    (
        format!("{year:04}-{month:02}-{day:02}"),
        format!("{:02}:{:02}:{:02}", rem / 3600, (rem % 3600) / 60, rem % 60),
    )
}

/// A stored `YYYY-MM-DD HH:MM:SS` (SQLite's `datetime('now')`, which is UTC) as Unix
/// milliseconds, or 0 when the text isn't one.
pub fn sqlite_to_unix_ms(text: &str) -> i64 {
    let parse = || -> Option<i64> {
        let (date, time) = text.trim().split_once(' ')?;
        let mut date = date.splitn(3, '-').map(str::parse::<i64>);
        let (year, month, day) = (date.next()?.ok()?, date.next()?.ok()?, date.next()?.ok()?);
        let mut time = time.splitn(3, ':').map(str::parse::<i64>);
        let (hour, minute, second) = (time.next()?.ok()?, time.next()?.ok()?, time.next()?.ok()?);
        let valid = (1..=12).contains(&month)
            && (1..=31).contains(&day)
            && (0..24).contains(&hour)
            && (0..60).contains(&minute)
            && (0..=60).contains(&second);
        valid.then(|| {
            let secs =
                days_from_civil(year, month, day) * 86_400 + hour * 3600 + minute * 60 + second;
            secs * 1000
        })
    };
    parse().unwrap_or(0)
}

/// An ISO 8601 time with a `Z` or a `±HH:MM` offset (`2026-05-01T14:30:00+01:00`, seconds and
/// fractions optional) as Unix milliseconds, or `None` when it isn't one. A time without an
/// offset is refused: nothing says which zone it is in.
pub fn parse_iso_ms(text: &str) -> Option<i64> {
    let text = text.trim();
    let (date, rest) = text.split_once(['T', 't', ' '])?;
    let mut date = date.splitn(3, '-').map(str::parse::<i64>);
    let (year, month, day) = (date.next()?.ok()?, date.next()?.ok()?, date.next()?.ok()?);
    let (clock, offset_secs) = if let Some(clock) = rest.strip_suffix(['Z', 'z']) {
        (clock, 0)
    } else {
        let at = rest.rfind(['+', '-'])?;
        let (clock, offset) = rest.split_at(at);
        let sign = if offset.starts_with('-') { -1 } else { 1 };
        let (hours, minutes) = offset[1..].split_once(':').unwrap_or((&offset[1..], "0"));
        let (hours, minutes) = (hours.parse::<i64>().ok()?, minutes.parse::<i64>().ok()?);
        if hours > 23 || minutes > 59 {
            return None;
        }
        (clock, sign * (hours * 3600 + minutes * 60))
    };
    let (clock, millis) = match clock.split_once('.') {
        Some((clock, fraction)) => {
            let digits: String = fraction.chars().take(3).collect();
            let padded = format!("{digits:0<3}");
            (clock, padded.parse::<i64>().ok()?)
        }
        None => (clock, 0),
    };
    let mut parts = clock.splitn(3, ':').map(str::parse::<i64>);
    let hour = parts.next()?.ok()?;
    let minute = parts.next()?.ok()?;
    let second = parts.next().transpose().ok()?.unwrap_or(0);
    let valid = (1..=12).contains(&month)
        && (1..=31).contains(&day)
        && (0..24).contains(&hour)
        && (0..60).contains(&minute)
        && (0..=60).contains(&second);
    valid.then(|| {
        let secs = days_from_civil(year, month, day) * 86_400 + hour * 3600 + minute * 60 + second;
        (secs - offset_secs) * 1000 + millis
    })
}

/// A proleptic Gregorian date to days since 1970-01-01 (Howard Hinnant's `days_from_civil`).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let yoe = year.rem_euclid(400);
    let doy = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Days since 1970-01-01 to a proleptic Gregorian date (Howard Hinnant's `civil_from_days`).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso_times_with_an_offset_read_back_in_utc() {
        let utc = parse_iso_ms("2026-05-01T13:30:00Z").unwrap();
        assert_eq!(iso_at_ms(utc), "2026-05-01T13:30:00.000Z");
        assert_eq!(parse_iso_ms("2026-05-01T14:30:00+01:00"), Some(utc));
        assert_eq!(parse_iso_ms("2026-05-01T08:30-05:00"), Some(utc));
        assert_eq!(parse_iso_ms("2026-05-01T13:30:00.25Z"), Some(utc + 250));
        assert_eq!(parse_iso_ms("2026-05-01T13:30:00"), None);
        assert_eq!(parse_iso_ms("tomorrow"), None);
    }

    #[test]
    fn dates_and_times_come_out_in_utc() {
        for (secs, date, time) in [
            (0, "1970-01-01", "00:00:00"),
            (951_782_400, "2000-02-29", "00:00:00"),
            (1_727_657_551, "2024-09-30", "00:52:31"),
            (4_102_444_799, "2099-12-31", "23:59:59"),
        ] {
            assert_eq!(utc(secs), (date.to_string(), time.to_string()));
            assert_eq!(
                sqlite_to_unix_ms(&format!("{date} {time}")),
                secs as i64 * 1000
            );
        }
        assert_eq!(sqlite_to_unix_ms(""), 0);
        assert_eq!(sqlite_to_unix_ms("1700000000"), 0);
        assert_eq!(sqlite_to_unix_ms("2024-13-01 00:00:00"), 0);
    }
}
