use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Time::{
    FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct LocalDate {
    pub year: u16,
    pub month: u16,
    pub day: u16,
}

impl LocalDate {
    pub fn mm_dd(&self) -> String {
        format!("{:02}-{:02}", self.month, self.day)
    }
}

pub fn local_now_systemtime() -> SYSTEMTIME {
    unsafe { GetLocalTime() }
}

pub fn today_local() -> LocalDate {
    let st = local_now_systemtime();
    LocalDate {
        year: st.wYear,
        month: st.wMonth,
        day: st.wDay,
    }
}

pub fn yesterday_local() -> LocalDate {
    let st = local_now_systemtime();
    let shifted = shift_systemtime_secs(st, -86_400).unwrap_or(st);
    LocalDate {
        year: shifted.wYear,
        month: shifted.wMonth,
        day: shifted.wDay,
    }
}

pub fn now_filename_stamp() -> String {
    let st = local_now_systemtime();
    format!(
        "{:04}{:02}{:02}_{:02}{:02}{:02}",
        st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond
    )
}

/// Parses an RFC3339 timestamp (e.g. "2026-12-08T09:50:57Z" or "2026-12-08T17:50:57+08:00")
/// and returns (LocalDate, "HH:MM", sortable_unix_like_ticks).
pub fn parse_rfc3339_to_local(s: &str) -> (LocalDate, String, i64) {
    if let Some((utc_st, ticks)) = parse_rfc3339_utc(s) {
        let mut local_st = SYSTEMTIME::default();
        let ok = unsafe { SystemTimeToTzSpecificLocalTime(None, &utc_st, &mut local_st).is_ok() };
        let st = if ok { local_st } else { utc_st };
        return (
            LocalDate {
                year: st.wYear,
                month: st.wMonth,
                day: st.wDay,
            },
            format!("{:02}:{:02}", st.wHour, st.wMinute),
            ticks,
        );
    }

    let st = local_now_systemtime();
    let ticks = systemtime_to_u64(st).unwrap_or(0) as i64;
    (
        LocalDate {
            year: st.wYear,
            month: st.wMonth,
            day: st.wDay,
        },
        format!("{:02}:{:02}", st.wHour, st.wMinute),
        ticks,
    )
}

fn parse_rfc3339_utc(s: &str) -> Option<(SYSTEMTIME, i64)> {
    let s = s.trim();
    if s.len() < 19 {
        return None;
    }
    let year: u16 = s.get(0..4)?.parse().ok()?;
    let month: u16 = s.get(5..7)?.parse().ok()?;
    let day: u16 = s.get(8..10)?.parse().ok()?;
    let hour: u16 = s.get(11..13)?.parse().ok()?;
    let minute: u16 = s.get(14..16)?.parse().ok()?;
    let second: u16 = s.get(17..19)?.parse().ok()?;

    let mut rest = &s[19..];
    if rest.starts_with('.') {
        let end = rest[1..]
            .find(|c: char| !c.is_ascii_digit())
            .map(|i| i + 1)
            .unwrap_or(rest.len());
        rest = &rest[end..];
    }

    let mut offset_secs: i64 = 0;
    if let Some(tz) = rest.strip_prefix('+') {
        offset_secs = parse_tz_offset(tz)?;
    } else if let Some(tz) = rest.strip_prefix('-') {
        offset_secs = -parse_tz_offset(tz)?;
    }

    let base_st = SYSTEMTIME {
        wYear: year,
        wMonth: month,
        wDay: day,
        wHour: hour,
        wMinute: minute,
        wSecond: second,
        ..Default::default()
    };

    let utc_st = if offset_secs != 0 {
        shift_systemtime_secs(base_st, -offset_secs)?
    } else {
        base_st
    };
    let ticks = systemtime_to_u64(utc_st)? as i64;
    Some((utc_st, ticks))
}

fn parse_tz_offset(tz: &str) -> Option<i64> {
    if tz.len() >= 5 && &tz[2..3] == ":" {
        let h: i64 = tz[0..2].parse().ok()?;
        let m: i64 = tz[3..5].parse().ok()?;
        Some(h * 3600 + m * 60)
    } else if tz.len() >= 4 {
        let h: i64 = tz[0..2].parse().ok()?;
        let m: i64 = tz[2..4].parse().ok()?;
        Some(h * 3600 + m * 60)
    } else {
        None
    }
}

fn systemtime_to_u64(st: SYSTEMTIME) -> Option<u64> {
    let mut ft = FILETIME::default();
    unsafe { SystemTimeToFileTime(&st, &mut ft).ok()? };
    Some(((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64))
}

fn shift_systemtime_secs(st: SYSTEMTIME, delta_secs: i64) -> Option<SYSTEMTIME> {
    let ticks = systemtime_to_u64(st)? as i128;
    let delta_ticks = (delta_secs as i128) * 10_000_000;
    let shifted = (ticks + delta_ticks).max(0) as u64;
    let ft = FILETIME {
        dwLowDateTime: (shifted & 0xFFFF_FFFF) as u32,
        dwHighDateTime: (shifted >> 32) as u32,
    };
    let mut out = SYSTEMTIME::default();
    unsafe { FileTimeToSystemTime(&ft, &mut out).ok()? };
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_rfc3339_order() {
        let (_, _, t1) = parse_rfc3339_to_local("2026-12-08T01:18:06Z");
        let (_, _, t2) = parse_rfc3339_to_local("2026-12-08T09:50:57.123Z");
        assert!(t2 > t1);
        let y = yesterday_local();
        let td = today_local();
        assert!(td > y);
    }
}
