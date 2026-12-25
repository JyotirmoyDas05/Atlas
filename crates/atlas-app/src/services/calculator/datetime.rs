//! Pure-Rust Gregorian date/time, world clock, holidays, and timestamp engine.

use std::time::{SystemTime, UNIX_EPOCH};

use super::{CalcKind, CalcPayload, CalcResult, format_number};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CivilDate {
    year: i32,
    month: u32,
    day: u32,
}

impl CivilDate {
    fn from_days(days: i64) -> Self {
        let z = days + 719_468;
        let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
        let doe = (z - era * 146_097) as u64;
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
        let y = yoe as i64 + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let year = (y + if m <= 2 { 1 } else { 0 }) as i32;
        Self {
            year,
            month: m as u32,
            day: d as u32,
        }
    }

    fn to_days(self) -> i64 {
        let y = self.year as i64 - if self.month <= 2 { 1 } else { 0 };
        let era = if y >= 0 { y } else { y - 399 } / 400;
        let yoe = (y - era * 400) as u64;
        let m = self.month as u64;
        let d = self.day as u64;
        let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe as i64 - 719_468
    }

    fn weekday(self) -> u32 {
        // 0=Sun, 1=Mon, ..., 6=Sat (1970-01-01 was Thursday=4)
        (self.to_days() + 4).rem_euclid(7) as u32
    }

    fn weekday_name(self) -> &'static str {
        WEEKDAYS[self.weekday() as usize]
    }

    fn month_name(self) -> &'static str {
        MONTHS[(self.month.clamp(1, 12) - 1) as usize]
    }

    fn fmt_short(self) -> String {
        format!("{} {}", self.day, self.month_name())
    }

    fn fmt_full(self) -> String {
        format!("{} {} {}", self.day, self.month_name(), self.year)
    }

    fn day_of_year(self) -> u32 {
        let start = CivilDate {
            year: self.year,
            month: 1,
            day: 1,
        };
        (self.to_days() - start.to_days() + 1) as u32
    }

    fn valid(year: i32, month: u32, day: u32) -> Option<Self> {
        if !(1..=12).contains(&month) || day == 0 {
            return None;
        }
        if day > days_in_month(year, month) {
            return None;
        }
        Some(Self { year, month, day })
    }

    fn add_months(self, delta: i32) -> Self {
        let total = self.year * 12 + (self.month as i32 - 1) + delta;
        let year = total.div_euclid(12);
        let month = total.rem_euclid(12) as u32 + 1;
        let day = self.day.min(days_in_month(year, month));
        Self { year, month, day }
    }
}

const WEEKDAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

fn is_leap(y: i32) -> bool {
    (y % 4 == 0 && y % 100 != 0) || (y % 400 == 0)
}

fn days_in_month(y: i32, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap(y) {
                29
            } else {
                28
            }
        }
        _ => 30,
    }
}

#[derive(Clone, Copy, Debug)]
struct LocalNow {
    unix_secs: i64,
    local_offset_secs: i64,
}

impl LocalNow {
    fn current() -> Self {
        let unix_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        Self {
            unix_secs,
            local_offset_secs: local_utc_offset_secs(),
        }
    }

    fn at_offset(self, offset_secs: i64) -> (CivilDate, u32, u32, u32) {
        let shifted = self.unix_secs + offset_secs;
        let days = shifted.div_euclid(86_400);
        let sod = shifted.rem_euclid(86_400);
        let h = (sod / 3600) as u32;
        let m = ((sod % 3600) / 60) as u32;
        let s = (sod % 60) as u32;
        (CivilDate::from_days(days), h, m, s)
    }

    fn local_parts(self) -> (CivilDate, u32, u32, u32) {
        self.at_offset(self.local_offset_secs)
    }

    fn local_secs(self) -> i64 {
        self.unix_secs + self.local_offset_secs
    }
}

#[cfg(windows)]
fn local_utc_offset_secs() -> i64 {
    use windows::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};
    let mut tzi = TIME_ZONE_INFORMATION::default();
    let mode = unsafe { GetTimeZoneInformation(&mut tzi) };
    let mut bias = tzi.Bias;
    if mode == 2 {
        bias += tzi.DaylightBias;
    } else if mode == 1 {
        bias += tzi.StandardBias;
    }
    -(bias as i64) * 60
}

#[cfg(not(windows))]
fn local_utc_offset_secs() -> i64 {
    0
}

fn fmt_clock_12(h: u32, m: u32) -> String {
    let suffix = if h < 12 { "am" } else { "pm" };
    let h12 = match h % 12 {
        0 => 12,
        x => x,
    };
    format!("{h12}:{m:02} {suffix}")
}

fn fmt_clock_12_upper(h: u32, m: u32) -> String {
    let suffix = if h < 12 { "AM" } else { "PM" };
    let h12 = match h % 12 {
        0 => 12,
        x => x,
    };
    format!("{h12}:{m:02} {suffix}")
}

fn make_dt(expr: String, src_badge: &str, display: String, copy: String, dst_badge: &str) -> CalcResult {
    CalcResult {
        expression: expr,
        source_badge: Some(src_badge.to_string()),
        target_badge: Some(dst_badge.to_string()),
        payload: CalcPayload::Value {
            display,
            copy_text: copy,
        },
        kind: CalcKind::DateTime,
        can_chain: false,
        freshness: None,
        live_tag: None,
    }
}

pub fn evaluate_datetime(raw: &str) -> Option<CalcResult> {
    let now = LocalNow::current();
    evaluate_datetime_at(raw, now)
}

#[cfg(test)]
pub(crate) fn evaluate_datetime_fixed(raw: &str, unix_secs: i64, local_offset_secs: i64) -> Option<CalcResult> {
    evaluate_datetime_at(
        raw,
        LocalNow {
            unix_secs,
            local_offset_secs,
        },
    )
}

fn evaluate_datetime_at(raw: &str, now: LocalNow) -> Option<CalcResult> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();

    // 1. Bare single moment keywords.
    let (today, lh, lm, ls) = now.local_parts();
    match lower.as_str() {
        "time" | "now" => {
            let clk = fmt_clock_12_upper(lh, lm);
            let tz_label = fmt_utc_offset(now.local_offset_secs);
            return Some(make_dt(
                today.fmt_full(),
                &tz_label,
                clk.clone(),
                clk,
                today.weekday_name(),
            ));
        }
        "today" => {
            let d = today.fmt_full();
            return Some(make_dt(
                "Today".to_string(),
                today.weekday_name(),
                d.clone(),
                d,
                "Date",
            ));
        }
        "tomorrow" => {
            let tm = CivilDate::from_days(today.to_days() + 1);
            let d = tm.fmt_full();
            return Some(make_dt(
                "Tomorrow".to_string(),
                tm.weekday_name(),
                d.clone(),
                d,
                "Date",
            ));
        }
        "yesterday" => {
            let yd = CivilDate::from_days(today.to_days() - 1);
            let d = yd.fmt_full();
            return Some(make_dt(
                "Yesterday".to_string(),
                yd.weekday_name(),
                d.clone(),
                d,
                "Date",
            ));
        }
        _ => {}
    }

    // 2. Unix / ISO timestamp conversions.
    if let Some(res) = try_unix_timestamp(&lower, now, today, lh, lm, ls) {
        return Some(res);
    }

    // 3. Date facts: week number, day of year, days left in year, days in month, age.
    if let Some(res) = try_date_facts(&lower, today, now) {
        return Some(res);
    }

    // 4. Time zones: `time in tokyo`, `5pm est in ist`, `5pm sf`, `diff london and tokyo`.
    if let Some(res) = try_time_zones(trimmed, &lower, now) {
        return Some(res);
    }

    // 5. Duration until / since (`hours until midnight`, `how many days until 1st jan`, `days until christmas`).
    if let Some(res) = try_until_since(&lower, now, today, lh, lm, ls) {
        return Some(res);
    }

    // 6. Span between two dates/times (`days between jan 1 and mar 1`, `may 1 to may 31`, `from 9:15 to 17:45`).
    if let Some(res) = try_date_span(&lower, now, today) {
        return Some(res);
    }

    // 7. Relative expressions (`today + 3 weeks`, `now + 90 min`, `3 weeks from now`, `45 days ago`, `5 weekdays from now`, `next friday`, `last monday`, `end of month`, `start of next year`, `monday in 2 weeks`).
    if let Some(res) = try_relative_datetime(&lower, now, today, lh, lm, ls) {
        return Some(res);
    }

    None
}

fn try_unix_timestamp(
    lower: &str,
    now: LocalNow,
    today: CivilDate,
    lh: u32,
    lm: u32,
    ls: u32,
) -> Option<CalcResult> {
    if matches!(
        lower,
        "now to unix" | "now in unix" | "current timestamp" | "unix timestamp" | "epoch" | "now unix"
    ) {
        let s = now.unix_secs.to_string();
        return Some(make_dt(
            format!("{} {:02}:{:02}:{:02}", today.fmt_short(), lh, lm, ls),
            "Now",
            s.clone(),
            s,
            "Unix Time",
        ));
    }
    if matches!(lower, "now to unix ms" | "now in unix ms" | "unix ms" | "epoch ms") {
        let ms = (now.unix_secs * 1000).to_string();
        return Some(make_dt(
            format!("{} {:02}:{:02}:{:02}", today.fmt_short(), lh, lm, ls),
            "Now",
            ms.clone(),
            ms,
            "Unix ms",
        ));
    }
    if matches!(lower, "now to iso" | "now in iso" | "iso timestamp" | "iso now") {
        let (utd, uh, um, us) = now.at_offset(0);
        let iso = format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
            utd.year, utd.month, utd.day, uh, um, us
        );
        return Some(make_dt("Now".to_string(), "UTC", iso.clone(), iso, "ISO 8601"));
    }
    for sep in [" to date", " in date", " as date", " to datetime"] {
        if let Some(num_str) = lower.strip_suffix(sep)
            && let Ok(raw_n) = num_str.trim().parse::<i64>()
        {
            let secs = if raw_n.abs() >= 100_000_000_000 {
                raw_n / 1000
            } else {
                raw_n
            };
            let shifted = secs + now.local_offset_secs;
            let d = CivilDate::from_days(shifted.div_euclid(86_400));
            let sod = shifted.rem_euclid(86_400);
            let h = (sod / 3600) as u32;
            let m = ((sod % 3600) / 60) as u32;
            let out = format!("{}, {}", d.fmt_full(), fmt_clock_12_upper(h, m));
            return Some(make_dt(raw_n.to_string(), "Unix", out.clone(), out, d.weekday_name()));
        }
    }
    None
}

fn try_date_facts(lower: &str, today: CivilDate, now: LocalNow) -> Option<CalcResult> {
    if matches!(lower, "week number" | "what week is it" | "week of year" | "current week") {
        let iso = iso_week_number(today);
        let s = format!("Week {iso}");
        return Some(make_dt(today.fmt_full(), today.weekday_name(), s, iso.to_string(), "ISO Week"));
    }
    if matches!(lower, "day of year" | "day of the year") {
        let doy = today.day_of_year();
        return Some(make_dt(
            today.fmt_full(),
            today.weekday_name(),
            format!("Day {doy}"),
            doy.to_string(),
            "Day of Year",
        ));
    }
    if let Some(rest) = lower.strip_prefix("days left in ") {
        let yr: i32 = rest.trim().parse().ok()?;
        if !(1900..=2200).contains(&yr) {
            return None;
        }
        let end = CivilDate { year: yr, month: 12, day: 31 };
        let start = if today.year == yr {
            today
        } else if today.year < yr {
            CivilDate { year: yr, month: 1, day: 1 }
        } else {
            return None;
        };
        let diff = end.to_days() - start.to_days();
        return Some(make_dt(
            format!("Days left in {yr}"),
            &today.fmt_short(),
            format!("{diff} days"),
            diff.to_string(),
            "Remaining",
        ));
    }
    if let Some(rest) = lower.strip_prefix("days in ") {
        let parts: Vec<&str> = rest.split_whitespace().collect();
        if parts.len() == 2
            && let Some(m) = parse_month(parts[0])
            && let Ok(yr) = parts[1].parse::<i32>()
            && (1900..=2200).contains(&yr)
        {
            let dim = days_in_month(yr, m);
            let mname = MONTHS[(m - 1) as usize];
            return Some(make_dt(
                format!("{mname} {yr}"),
                "Calendar",
                format!("{dim} days"),
                dim.to_string(),
                "Days",
            ));
        }
        if parts.len() == 1
            && let Ok(yr) = parts[0].parse::<i32>()
            && (1900..=2200).contains(&yr)
        {
            let diy = if is_leap(yr) { 366 } else { 365 };
            return Some(make_dt(
                yr.to_string(),
                if is_leap(yr) { "Leap Year" } else { "Year" },
                format!("{diy} days"),
                diy.to_string(),
                "Days",
            ));
        }
    }
    if let Some(rest) = lower
        .strip_prefix("age ")
        .or_else(|| lower.strip_prefix("born "))
        && let Some(dob) = parse_date_with_year(rest.trim())
    {
        if dob.to_days() > today.to_days() {
            return None;
        }
        let mut years = today.year - dob.year;
        if (today.month, today.day) < (dob.month, dob.day) {
            years -= 1;
        }
        let _ = now;
        return Some(make_dt(
            format!("Born {}", dob.fmt_full()),
            dob.weekday_name(),
            format!("{years} years old"),
            years.to_string(),
            "Age",
        ));
    }
    None
}

fn iso_week_number(d: CivilDate) -> u32 {
    let dow = (d.weekday() + 6) % 7; // Mon=0..Sun=6
    let thu = CivilDate::from_days(d.to_days() + (3 - dow as i64));
    let jan1 = CivilDate {
        year: thu.year,
        month: 1,
        day: 1,
    };
    ((thu.to_days() - jan1.to_days()) / 7 + 1) as u32
}

fn try_time_zones(trimmed: &str, lower: &str, now: LocalNow) -> Option<CalcResult> {
    // 1. Time difference: `time difference between X and Y`, `diff X and Y`.
    if let Some(rest) = lower
        .strip_prefix("time difference between ")
        .or_else(|| lower.strip_prefix("time diff between "))
        .or_else(|| lower.strip_prefix("diff between "))
        .or_else(|| lower.strip_prefix("diff "))
        && let Some((a_raw, b_raw)) = split_and_or_to(rest)
    {
        let (today_utc, _, _, _) = now.at_offset(0);
        let za = resolve_zone(a_raw.trim(), today_utc)?;
        let zb = resolve_zone(b_raw.trim(), today_utc)?;
        let diff_secs = zb.offset_secs - za.offset_secs;
        let hrs = diff_secs as f64 / 3600.0;
        let sign = if hrs >= 0.0 { "+" } else { "" };
        let disp = format!("{sign}{} hr", format_number(hrs, 2));
        return Some(make_dt(
            format!("{} → {}", za.label, zb.label),
            &za.label,
            disp.clone(),
            disp,
            &zb.label,
        ));
    }

    // 2. Date in zone: `date in tokyo`, `tokyo date`.
    if let Some(place) = lower
        .strip_prefix("date in ")
        .or_else(|| lower.strip_suffix(" date"))
    {
        let (today_utc, _, _, _) = now.at_offset(0);
        if let Some(z) = resolve_zone(place.trim(), today_utc) {
            let (d, _, _, _) = now.at_offset(z.offset_secs);
            let out = d.fmt_full();
            return Some(make_dt(
                format!("Date in {}", z.label),
                d.weekday_name(),
                out.clone(),
                out,
                &z.label,
            ));
        }
    }

    // 3. Current time in zone: `time in tokyo`, `now in london`, `tokyo time`, `time tokyo`.
    let time_place = lower
        .strip_prefix("what time is it in ")
        .or_else(|| lower.strip_prefix("the time in "))
        .or_else(|| lower.strip_prefix("local time in "))
        .or_else(|| lower.strip_prefix("time now in "))
        .or_else(|| lower.strip_prefix("time in "))
        .or_else(|| lower.strip_prefix("now in "))
        .or_else(|| lower.strip_prefix("time "))
        .or_else(|| lower.strip_suffix(" local time"))
        .or_else(|| lower.strip_suffix(" timezone"))
        .or_else(|| lower.strip_suffix(" time zone"))
        .or_else(|| lower.strip_suffix(" time"));
    if let Some(place) = time_place {
        let p = place.trim().trim_end_matches(" now").trim();
        let (today_utc, _, _, _) = now.at_offset(0);
        if !p.is_empty() && let Some(z) = resolve_zone(p, today_utc) {
            let (d, h, m, _) = now.at_offset(z.offset_secs);
            let clk = fmt_clock_12_upper(h, m);
            let local_d = now.local_parts().0;
            let day_note = day_diff_suffix(local_d, d);
            return Some(make_dt(
                fmt_clock_12_upper(now.local_parts().1, now.local_parts().2),
                &fmt_utc_offset(now.local_offset_secs),
                format!("{clk}{day_note}"),
                clk,
                &z.label,
            ));
        }
    }

    // 4. Clock conversion between zones: `5pm est in ist`, `3:30pm london in sf`, `14:00 utc to tokyo`, `5pm sf`.
    let (today_utc, _, _, _) = now.at_offset(0);
    for sep in [" to ", " in ", " into ", " as ", " -> ", " → "] {
        if let Some(idx) = lower.rfind(sep) {
            let lhs = lower[..idx].trim();
            let rhs = lower[idx + sep.len()..].trim();
            if let Some(dst_z) = resolve_zone(rhs, today_utc)
                && let Some((h, m, src_part)) = parse_leading_clock(lhs)
            {
                let (src_z_label, src_offset) = if src_part.is_empty() {
                    let lbl = fmt_utc_offset(now.local_offset_secs);
                    (lbl, now.local_offset_secs)
                } else {
                    let sz = resolve_zone(src_part, today_utc)?;
                    (sz.label, sz.offset_secs)
                };
                let (src_d, _, _, _) = now.at_offset(src_offset);
                let src_unix = src_d.to_days() * 86_400 + (h as i64) * 3600 + (m as i64) * 60 - src_offset;
                let dst_shifted = src_unix + dst_z.offset_secs;
                let dst_d = CivilDate::from_days(dst_shifted.div_euclid(86_400));
                let dst_sod = dst_shifted.rem_euclid(86_400);
                let dh = (dst_sod / 3600) as u32;
                let dm = ((dst_sod % 3600) / 60) as u32;
                let dst_clk = fmt_clock_12_upper(dh, dm);
                let src_clk = fmt_clock_12_upper(h, m);
                let note = day_diff_suffix(src_d, dst_d);
                return Some(make_dt(
                    src_clk,
                    &src_z_label,
                    format!("{dst_clk}{note}"),
                    dst_clk,
                    &dst_z.label,
                ));
            }
        }
    }

    // Bare `<clock> <zone>` -> convert to local clock (`5pm sf`).
    if let Some((h, m, src_part)) = parse_leading_clock(lower)
        && !src_part.is_empty()
        && let Some(src_z) = resolve_zone(src_part, today_utc)
    {
        let (src_d, _, _, _) = now.at_offset(src_z.offset_secs);
        let src_unix = src_d.to_days() * 86_400 + (h as i64) * 3600 + (m as i64) * 60 - src_z.offset_secs;
        let dst_shifted = src_unix + now.local_offset_secs;
        let dst_d = CivilDate::from_days(dst_shifted.div_euclid(86_400));
        let dst_sod = dst_shifted.rem_euclid(86_400);
        let dh = (dst_sod / 3600) as u32;
        let dm = ((dst_sod % 3600) / 60) as u32;
        let dst_clk = fmt_clock_12_upper(dh, dm);
        let src_clk = fmt_clock_12_upper(h, m);
        let note = day_diff_suffix(src_d, dst_d);
        let _ = trimmed;
        return Some(make_dt(
            src_clk,
            &src_z.label,
            format!("{dst_clk}{note}"),
            dst_clk,
            &fmt_utc_offset(now.local_offset_secs),
        ));
    }

    None
}

fn day_diff_suffix(src: CivilDate, dst: CivilDate) -> &'static str {
    match dst.to_days() - src.to_days() {
        1 => " (tomorrow)",
        -1 => " (yesterday)",
        _ => "",
    }
}

fn try_until_since(
    lower: &str,
    now: LocalNow,
    today: CivilDate,
    lh: u32,
    lm: u32,
    ls: u32,
) -> Option<CalcResult> {
    let cleaned = lower
        .strip_prefix("how many ")
        .unwrap_or(lower);

    let (unit_str, is_since, target_str) = if let Some(idx) = cleaned.find(" until ") {
        (cleaned[..idx].trim(), false, cleaned[idx + 7..].trim())
    } else if let Some(idx) = cleaned.find(" till ") {
        (cleaned[..idx].trim(), false, cleaned[idx + 6..].trim())
    } else if let Some(idx) = cleaned.find(" since ") {
        (cleaned[..idx].trim(), true, cleaned[idx + 7..].trim())
    } else {
        return None;
    };

    let unit = parse_time_unit_name(unit_str)?;
    let now_local_secs = now.local_secs();
    let cur_clock = fmt_clock_12(lh, lm);

    // Check clock target first (`midnight`, `noon`, `5pm`, `17:30`).
    if let Some((th, tm)) = parse_clock_only(target_str) {
        let mut target_days = today.to_days();
        let mut target_secs = target_days * 86_400 + (th as i64) * 3600 + (tm as i64) * 60;
        if !is_since && target_secs <= now_local_secs {
            target_days += 1;
            target_secs = target_days * 86_400 + (th as i64) * 3600 + (tm as i64) * 60;
        } else if is_since && target_secs > now_local_secs {
            target_days -= 1;
            target_secs = target_days * 86_400 + (th as i64) * 3600 + (tm as i64) * 60;
        }
        let delta_secs = if is_since {
            now_local_secs - target_secs
        } else {
            target_secs - now_local_secs
        };
        let target_badge = fmt_clock_12(th, tm);
        let val = delta_secs as f64 / unit.secs;
        let _ = ls;
        let disp = format!("{} {}", format_number(val, 10), unit.label(val));
        let copy = format_number(val, 10);
        return Some(make_dt(
            if is_since {
                format!("{unit_str} since {target_badge}")
            } else {
                format!("{unit_str} until {target_badge}")
            },
            &cur_clock,
            disp,
            copy,
            &target_badge,
        ));
    }

    // Check date target (`christmas`, `1st jan`, `new year`, `easter`, `dec 31`, `jan 1 2025`).
    let target_date = parse_date_biased(target_str, today, is_since)?;
    let diff_days = if is_since {
        today.to_days() - target_date.to_days()
    } else {
        target_date.to_days() - today.to_days()
    };
    let val = (diff_days as f64 * 86_400.0) / unit.secs;
    let disp = format!("{} {}", format_number(val, 4), unit.label(val));
    let copy = format_number(val, 4);
    let badge = target_date.fmt_full();
    Some(make_dt(
        if is_since {
            format!("{unit_str} since {}", target_date.fmt_short())
        } else {
            format!("{unit_str} until {}", target_date.fmt_short())
        },
        &today.fmt_short(),
        disp,
        copy,
        &badge,
    ))
}

fn try_date_span(lower: &str, _now: LocalNow, today: CivilDate) -> Option<CalcResult> {
    let (prefix_unit, rest) = if let Some(idx) = lower.find(" between ") {
        let u = lower[..idx].trim();
        let r = lower[idx + 9..].trim();
        let unit = if u.is_empty() {
            TimeOutUnit::days()
        } else {
            parse_time_unit_name(u)?
        };
        (Some(unit), r)
    } else if let Some(r) = lower.strip_prefix("from ") {
        (None, r.trim())
    } else {
        (None, lower)
    };

    let (a_str, b_str) = if let Some(idx) = rest.find(" and ") {
        (rest[..idx].trim(), rest[idx + 5..].trim())
    } else if let Some(idx) = rest.find(" to ") {
        (rest[..idx].trim(), rest[idx + 4..].trim())
    } else {
        return None;
    };

    // Clock-to-clock span (`from 9:15 to 17:45`).
    if let (Some((ah, am)), Some((bh, bm))) = (parse_clock_only(a_str), parse_clock_only(b_str)) {
        let mut delta = (bh as i64 * 60 + bm as i64) - (ah as i64 * 60 + am as i64);
        if delta < 0 {
            delta += 24 * 60;
        }
        let secs = delta * 60;
        let unit = prefix_unit.unwrap_or(TimeOutUnit::hours());
        let val = secs as f64 / unit.secs;
        let disp = format!("{} {}", format_number(val, 4), unit.label(val));
        return Some(make_dt(
            format!("{} → {}", fmt_clock_12(ah, am), fmt_clock_12(bh, bm)),
            &fmt_clock_12(ah, am),
            disp,
            format_number(val, 4),
            &fmt_clock_12(bh, bm),
        ));
    }

    // Only accept date spans when at least one side has letters/ISO/dot (avoid `5/2 to 1/2`).
    if !a_str.bytes().any(|b| b.is_ascii_alphabetic() || b == b'-' || b == b'.')
        && !b_str.bytes().any(|b| b.is_ascii_alphabetic() || b == b'-' || b == b'.')
    {
        return None;
    }
    let da = parse_date_biased(a_str, today, false)?;
    let db = parse_date_biased(b_str, da, false)?;
    let unit = prefix_unit.unwrap_or(TimeOutUnit::days());
    let val = ((db.to_days() - da.to_days()) as f64 * 86_400.0) / unit.secs;
    let disp = format!("{} {}", format_number(val, 4), unit.label(val));
    Some(make_dt(
        format!("{} → {}", da.fmt_short(), db.fmt_short()),
        &da.fmt_short(),
        disp,
        format_number(val, 4),
        &db.fmt_short(),
    ))
}

fn try_relative_datetime(
    lower: &str,
    now: LocalNow,
    today: CivilDate,
    lh: u32,
    lm: u32,
    _ls: u32,
) -> Option<CalcResult> {
    // Named period edges.
    match lower {
        "end of month" | "end of this month" => {
            let d = CivilDate {
                year: today.year,
                month: today.month,
                day: days_in_month(today.year, today.month),
            };
            return Some(make_dt("End of month".to_string(), d.weekday_name(), d.fmt_full(), d.fmt_full(), "Date"));
        }
        "end of year" | "end of this year" => {
            let d = CivilDate { year: today.year, month: 12, day: 31 };
            return Some(make_dt("End of year".to_string(), d.weekday_name(), d.fmt_full(), d.fmt_full(), "Date"));
        }
        "start of next year" | "beginning of next year" => {
            let d = CivilDate { year: today.year + 1, month: 1, day: 1 };
            return Some(make_dt("Start of next year".to_string(), d.weekday_name(), d.fmt_full(), d.fmt_full(), "Date"));
        }
        "start of month" | "start of this month" => {
            let d = CivilDate { year: today.year, month: today.month, day: 1 };
            return Some(make_dt("Start of month".to_string(), d.weekday_name(), d.fmt_full(), d.fmt_full(), "Date"));
        }
        "next week" => {
            let d = CivilDate::from_days(today.to_days() + 7);
            return Some(make_dt("Next week".to_string(), d.weekday_name(), d.fmt_full(), d.fmt_full(), "Date"));
        }
        "last week" => {
            let d = CivilDate::from_days(today.to_days() - 7);
            return Some(make_dt("Last week".to_string(), d.weekday_name(), d.fmt_full(), d.fmt_full(), "Date"));
        }
        "next month" => {
            let d = today.add_months(1);
            return Some(make_dt("Next month".to_string(), d.weekday_name(), d.fmt_full(), d.fmt_full(), "Date"));
        }
        "last month" => {
            let d = today.add_months(-1);
            return Some(make_dt("Last month".to_string(), d.weekday_name(), d.fmt_full(), d.fmt_full(), "Date"));
        }
        "next year" => {
            let d = today.add_months(12);
            return Some(make_dt("Next year".to_string(), d.weekday_name(), d.fmt_full(), d.fmt_full(), "Date"));
        }
        "last year" => {
            let d = today.add_months(-12);
            return Some(make_dt("Last year".to_string(), d.weekday_name(), d.fmt_full(), d.fmt_full(), "Date"));
        }
        _ => {}
    }

    // `next <weekday>`, `last <weekday>`.
    if let Some(wd_str) = lower.strip_prefix("next ")
        && let Some(target_wd) = parse_weekday(wd_str.trim())
    {
        let diff = (target_wd as i64 - today.weekday() as i64).rem_euclid(7);
        let add = if diff == 0 { 7 } else { diff };
        let d = CivilDate::from_days(today.to_days() + add);
        return Some(make_dt(
            format!("Next {}", d.weekday_name()),
            &today.fmt_short(),
            d.fmt_full(),
            d.fmt_full(),
            d.weekday_name(),
        ));
    }
    if let Some(wd_str) = lower.strip_prefix("last ")
        && let Some(target_wd) = parse_weekday(wd_str.trim())
    {
        let diff = (today.weekday() as i64 - target_wd as i64).rem_euclid(7);
        let sub = if diff == 0 { 7 } else { diff };
        let d = CivilDate::from_days(today.to_days() - sub);
        return Some(make_dt(
            format!("Last {}", d.weekday_name()),
            &today.fmt_short(),
            d.fmt_full(),
            d.fmt_full(),
            d.weekday_name(),
        ));
    }

    // `monday in 2 weeks`.
    if let Some(idx) = lower.find(" in ") {
        let lhs = lower[..idx].trim();
        let rhs = lower[idx + 4..].trim();
        if let Some(target_wd) = parse_weekday(lhs)
            && let Some(dur) = parse_rel_duration(rhs)
            && dur.kind == RelDurKind::Weeks
        {
            let landed = CivilDate::from_days(today.to_days() + dur.amount * 7);
            let cur_mon = (landed.weekday() + 6) % 7;
            let tgt_mon = (target_wd + 6) % 7;
            let d = CivilDate::from_days(landed.to_days() + (tgt_mon as i64 - cur_mon as i64));
            return Some(make_dt(
                lower.to_string(),
                &today.fmt_short(),
                d.fmt_full(),
                d.fmt_full(),
                d.weekday_name(),
            ));
        }
    }

    // `today + 3 weeks`, `now + 90 min`, `today + 10 business days`, `today - 5 days`.
    for (op_pat, sign) in [(" + ", 1i64), (" - ", -1i64)] {
        if let Some(idx) = lower.find(op_pat) {
            let lhs = lower[..idx].trim();
            let rhs = lower[idx + op_pat.len()..].trim();
            if let Some(dur) = parse_rel_duration(rhs) {
                if lhs == "now" {
                    let secs = now.local_secs() + sign * dur.to_approx_secs();
                    let d = CivilDate::from_days(secs.div_euclid(86_400));
                    let sod = secs.rem_euclid(86_400);
                    let h = (sod / 3600) as u32;
                    let m = ((sod % 3600) / 60) as u32;
                    let disp = if d == today && dur.is_subday() {
                        fmt_clock_12_upper(h, m)
                    } else {
                        format!("{}, {}", d.fmt_full(), fmt_clock_12_upper(h, m))
                    };
                    return Some(make_dt(
                        lower.to_string(),
                        &fmt_clock_12_upper(lh, lm),
                        disp.clone(),
                        disp,
                        d.weekday_name(),
                    ));
                }
                let base_date = if lhs == "today" {
                    today
                } else if lhs == "tomorrow" {
                    CivilDate::from_days(today.to_days() + 1)
                } else if lhs == "yesterday" {
                    CivilDate::from_days(today.to_days() - 1)
                } else {
                    parse_date_biased(lhs, today, false)?
                };
                let target = apply_rel_date(base_date, dur, sign);
                let out = target.fmt_full();
                return Some(make_dt(
                    lower.to_string(),
                    &base_date.fmt_short(),
                    out.clone(),
                    out,
                    target.weekday_name(),
                ));
            }
        }
    }

    // `3 weeks from now`, `5 weekdays from now`, `45 days ago`, `in 5 days`.
    if let Some(dur_str) = lower.strip_suffix(" from now").or_else(|| lower.strip_suffix(" from today"))
        && let Some(dur) = parse_rel_duration(dur_str.trim())
    {
        return Some(format_from_now(lower, dur, 1, now, today, lh, lm));
    }
    if let Some(dur_str) = lower.strip_suffix(" ago")
        && let Some(dur) = parse_rel_duration(dur_str.trim())
    {
        return Some(format_from_now(lower, dur, -1, now, today, lh, lm));
    }
    if let Some(dur_str) = lower.strip_prefix("in ")
        && let Some(dur) = parse_rel_duration(dur_str.trim())
    {
        return Some(format_from_now(lower, dur, 1, now, today, lh, lm));
    }

    None
}

fn format_from_now(
    expr: &str,
    dur: RelDur,
    sign: i64,
    now: LocalNow,
    today: CivilDate,
    lh: u32,
    lm: u32,
) -> CalcResult {
    if dur.is_subday() {
        let secs = now.local_secs() + sign * dur.to_approx_secs();
        let d = CivilDate::from_days(secs.div_euclid(86_400));
        let sod = secs.rem_euclid(86_400);
        let h = (sod / 3600) as u32;
        let m = ((sod % 3600) / 60) as u32;
        let disp = if d == today {
            fmt_clock_12_upper(h, m)
        } else {
            format!("{}, {}", d.fmt_full(), fmt_clock_12_upper(h, m))
        };
        make_dt(
            expr.to_string(),
            &fmt_clock_12_upper(lh, lm),
            disp.clone(),
            disp,
            d.weekday_name(),
        )
    } else {
        let d = apply_rel_date(today, dur, sign);
        let out = d.fmt_full();
        make_dt(expr.to_string(), &today.fmt_short(), out.clone(), out, d.weekday_name())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RelDurKind {
    Secs,
    Mins,
    Hours,
    Days,
    Weekdays,
    Weeks,
    Months,
    Years,
}

#[derive(Clone, Copy)]
struct RelDur {
    amount: i64,
    kind: RelDurKind,
}

impl RelDur {
    fn is_subday(self) -> bool {
        matches!(self.kind, RelDurKind::Secs | RelDurKind::Mins | RelDurKind::Hours)
    }

    fn to_approx_secs(self) -> i64 {
        match self.kind {
            RelDurKind::Secs => self.amount,
            RelDurKind::Mins => self.amount * 60,
            RelDurKind::Hours => self.amount * 3600,
            RelDurKind::Days => self.amount * 86_400,
            RelDurKind::Weekdays => self.amount * 86_400,
            RelDurKind::Weeks => self.amount * 7 * 86_400,
            RelDurKind::Months => self.amount * 30 * 86_400,
            RelDurKind::Years => self.amount * 365 * 86_400,
        }
    }
}

fn parse_rel_duration(s: &str) -> Option<RelDur> {
    let parts: Vec<&str> = s.split_whitespace().collect();
    let (num_str, unit_str) = if parts.len() == 1 {
        let split = parts[0].find(|c: char| !c.is_ascii_digit())?;
        if split == 0 {
            return None;
        }
        (&parts[0][..split], &parts[0][split..])
    } else {
        let n = parts[0];
        let u = s[n.len()..].trim();
        (n, u)
    };
    let amount: i64 = num_str.parse().ok()?;
    if amount <= 0 || amount > 100_000 {
        return None;
    }
    let kind = match unit_str {
        "s" | "sec" | "secs" | "second" | "seconds" => RelDurKind::Secs,
        "m" | "min" | "mins" | "minute" | "minutes" => RelDurKind::Mins,
        "h" | "hr" | "hrs" | "hour" | "hours" => RelDurKind::Hours,
        "d" | "day" | "days" => RelDurKind::Days,
        "weekday" | "weekdays" | "workday" | "workdays" | "work day" | "work days"
        | "business day" | "business days" => RelDurKind::Weekdays,
        "w" | "wk" | "wks" | "week" | "weeks" => RelDurKind::Weeks,
        "mo" | "month" | "months" => RelDurKind::Months,
        "y" | "yr" | "yrs" | "year" | "years" => RelDurKind::Years,
        _ => return None,
    };
    Some(RelDur { amount, kind })
}

fn apply_rel_date(base: CivilDate, dur: RelDur, sign: i64) -> CivilDate {
    match dur.kind {
        RelDurKind::Days => CivilDate::from_days(base.to_days() + sign * dur.amount),
        RelDurKind::Weeks => CivilDate::from_days(base.to_days() + sign * dur.amount * 7),
        RelDurKind::Months => base.add_months((sign * dur.amount) as i32),
        RelDurKind::Years => base.add_months((sign * dur.amount * 12) as i32),
        RelDurKind::Weekdays => add_business_days(base, sign * dur.amount),
        _ => CivilDate::from_days((base.to_days() * 86_400 + sign * dur.to_approx_secs()).div_euclid(86_400)),
    }
}

fn add_business_days(base: CivilDate, delta: i64) -> CivilDate {
    let mut days = base.to_days();
    let step = if delta >= 0 { 1 } else { -1 };
    let mut rem = delta.abs();
    while rem > 0 {
        days += step;
        let wd = CivilDate::from_days(days).weekday();
        if wd != 0 && wd != 6 {
            rem -= 1;
        }
    }
    CivilDate::from_days(days)
}

#[derive(Clone, Copy)]
struct TimeOutUnit {
    secs: f64,
    singular: &'static str,
    plural: &'static str,
}

impl TimeOutUnit {
    fn hours() -> Self {
        Self { secs: 3600.0, singular: "hour", plural: "hours" }
    }
    fn days() -> Self {
        Self { secs: 86_400.0, singular: "day", plural: "days" }
    }
    fn label(self, val: f64) -> &'static str {
        if (val - 1.0).abs() < 1e-9 {
            self.singular
        } else {
            self.plural
        }
    }
}

fn parse_time_unit_name(s: &str) -> Option<TimeOutUnit> {
    match s {
        "s" | "sec" | "secs" | "second" | "seconds" => Some(TimeOutUnit { secs: 1.0, singular: "second", plural: "seconds" }),
        "m" | "min" | "mins" | "minute" | "minutes" => Some(TimeOutUnit { secs: 60.0, singular: "minute", plural: "minutes" }),
        "h" | "hr" | "hrs" | "hour" | "hours" => Some(TimeOutUnit::hours()),
        "d" | "day" | "days" => Some(TimeOutUnit::days()),
        "wk" | "wks" | "week" | "weeks" => Some(TimeOutUnit { secs: 7.0 * 86_400.0, singular: "week", plural: "weeks" }),
        "mo" | "month" | "months" => Some(TimeOutUnit { secs: 30.436875 * 86_400.0, singular: "month", plural: "months" }),
        "yr" | "yrs" | "year" | "years" => Some(TimeOutUnit { secs: 365.2425 * 86_400.0, singular: "year", plural: "years" }),
        _ => None,
    }
}

fn parse_date_with_year(s: &str) -> Option<CivilDate> {
    if let Some((y, m, d)) = parse_iso_date(s) {
        return CivilDate::valid(y, m, d);
    }
    let clean = strip_ordinals(s);
    let parts: Vec<&str> = clean.split_whitespace().collect();
    if parts.len() == 3 {
        if let (Ok(d), Some(m), Ok(y)) = (parts[0].parse::<u32>(), parse_month(parts[1]), parts[2].parse::<i32>()) {
            return CivilDate::valid(expand_year(y), m, d);
        }
        if let (Some(m), Ok(d), Ok(y)) = (parse_month(parts[0]), parts[1].parse::<u32>(), parts[2].parse::<i32>()) {
            return CivilDate::valid(expand_year(y), m, d);
        }
    }
    None
}

fn parse_date_biased(s: &str, ref_date: CivilDate, is_since: bool) -> Option<CivilDate> {
    let t = s.trim();
    match t {
        "today" => return Some(ref_date),
        "tomorrow" => return Some(CivilDate::from_days(ref_date.to_days() + 1)),
        "yesterday" => return Some(CivilDate::from_days(ref_date.to_days() - 1)),
        _ => {}
    }
    if let Some(d) = parse_date_with_year(t) {
        return Some(d);
    }
    // Check named holidays.
    if let Some(d) = resolve_holiday(t, ref_date, is_since) {
        return Some(d);
    }
    // Day + month (`1st jan`, `jan 1`, `dec 31`, `25th of december`).
    let clean = strip_ordinals(t);
    let parts: Vec<&str> = clean.split_whitespace().collect();
    let (m, d) = if parts.len() == 2 {
        if let (Ok(day), Some(mon)) = (parts[0].parse::<u32>(), parse_month(parts[1])) {
            (mon, day)
        } else if let (Some(mon), Ok(day)) = (parse_month(parts[0]), parts[1].parse::<u32>()) {
            (mon, day)
        } else {
            return None;
        }
    } else {
        return None;
    };

    let mut cand = CivilDate::valid(ref_date.year, m, d)?;
    if !is_since && cand.to_days() < ref_date.to_days() {
        cand = CivilDate::valid(ref_date.year + 1, m, d).or_else(|| CivilDate::valid(ref_date.year + 4, m, d))?;
    } else if is_since && cand.to_days() > ref_date.to_days() {
        cand = CivilDate::valid(ref_date.year - 1, m, d).or_else(|| CivilDate::valid(ref_date.year - 4, m, d))?;
    }
    Some(cand)
}

fn resolve_holiday(name: &str, ref_date: CivilDate, is_since: bool) -> Option<CivilDate> {
    let pick = |year: i32| -> Option<CivilDate> {
        match name {
            "christmas" | "christmas day" | "xmas" => CivilDate::valid(year, 12, 25),
            "christmas eve" => CivilDate::valid(year, 12, 24),
            "boxing day" => CivilDate::valid(year, 12, 26),
            "new year" | "new years" | "new year's" | "new year's day" | "new years day" => {
                CivilDate::valid(year, 1, 1)
            }
            "new year's eve" | "new years eve" | "nye" => CivilDate::valid(year, 12, 31),
            "halloween" => CivilDate::valid(year, 10, 31),
            "valentine's day" | "valentines day" | "valentine" => CivilDate::valid(year, 2, 14),
            "orthodox christmas" => CivilDate::valid(year, 1, 7),
            "easter" | "easter sunday" => Some(gregorian_easter(year)),
            "good friday" => Some(CivilDate::from_days(gregorian_easter(year).to_days() - 2)),
            "easter monday" => Some(CivilDate::from_days(gregorian_easter(year).to_days() + 1)),
            _ => None,
        }
    };
    let mut cand = pick(ref_date.year)?;
    if !is_since && cand.to_days() < ref_date.to_days() {
        cand = pick(ref_date.year + 1)?;
    } else if is_since && cand.to_days() > ref_date.to_days() {
        cand = pick(ref_date.year - 1)?;
    }
    Some(cand)
}

/// Anonymous Gregorian computus for Easter Sunday.
fn gregorian_easter(year: i32) -> CivilDate {
    let a = year % 19;
    let b = year / 100;
    let c = year % 100;
    let d = b / 4;
    let e = b % 4;
    let f = (b + 8) / 25;
    let g = (b - f + 1) / 3;
    let h = (19 * a + b - d - g + 15) % 30;
    let i = c / 4;
    let k = c % 4;
    let l = (32 + 2 * e + 2 * i - h - k) % 7;
    let m = (a + 11 * h + 22 * l) / 451;
    let month = ((h + l - 7 * m + 114) / 31) as u32;
    let day = (((h + l - 7 * m + 114) % 31) + 1) as u32;
    CivilDate { year, month, day }
}

fn strip_ordinals(s: &str) -> String {
    let words: Vec<String> = s
        .split_whitespace()
        .filter(|w| !matches!(*w, "the" | "of"))
        .map(|w| {
            let trimmed = w.trim_end_matches([',', '.']);
            for suf in ["st", "nd", "rd", "th"] {
                if let Some(stem) = trimmed.strip_suffix(suf)
                    && !stem.is_empty()
                    && stem.bytes().all(|b| b.is_ascii_digit())
                {
                    return stem.to_string();
                }
            }
            trimmed.to_string()
        })
        .collect();
    words.join(" ")
}

fn parse_iso_date(s: &str) -> Option<(i32, u32, u32)> {
    let parts: Vec<&str> = s.split('-').collect();
    if parts.len() == 3 && parts[0].len() == 4 {
        return Some((parts[0].parse().ok()?, parts[1].parse().ok()?, parts[2].parse().ok()?));
    }
    None
}

fn expand_year(y: i32) -> i32 {
    if (0..=68).contains(&y) {
        2000 + y
    } else if (69..=99).contains(&y) {
        1900 + y
    } else {
        y
    }
}

fn parse_month(s: &str) -> Option<u32> {
    match s {
        "jan" | "january" => Some(1),
        "feb" | "february" => Some(2),
        "mar" | "march" => Some(3),
        "apr" | "april" => Some(4),
        "may" => Some(5),
        "jun" | "june" => Some(6),
        "jul" | "july" => Some(7),
        "aug" | "august" => Some(8),
        "sep" | "sept" | "september" => Some(9),
        "oct" | "october" => Some(10),
        "nov" | "november" => Some(11),
        "dec" | "december" => Some(12),
        _ => None,
    }
}

fn parse_weekday(s: &str) -> Option<u32> {
    match s {
        "sun" | "sunday" => Some(0),
        "mon" | "monday" => Some(1),
        "tue" | "tues" | "tuesday" => Some(2),
        "wed" | "wednesday" => Some(3),
        "thu" | "thur" | "thurs" | "thursday" => Some(4),
        "fri" | "friday" => Some(5),
        "sat" | "saturday" => Some(6),
        _ => None,
    }
}

fn parse_clock_only(s: &str) -> Option<(u32, u32)> {
    match s {
        "midnight" => return Some((0, 0)),
        "noon" | "midday" => return Some((12, 0)),
        _ => {}
    }
    let (h, m, rest) = parse_leading_clock(s)?;
    if rest.is_empty() {
        Some((h, m))
    } else {
        None
    }
}

fn parse_leading_clock(s: &str) -> Option<(u32, u32, &str)> {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i == 0 || i > 2 {
        return None;
    }
    let mut h: u32 = s[..i].parse().ok()?;
    let mut m: u32 = 0;
    let mut has_colon = false;
    if i < bytes.len() && bytes[i] == b':' {
        has_colon = true;
        i += 1;
        let ms = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if i - ms != 2 {
            return None;
        }
        m = s[ms..i].parse().ok()?;
    }
    let after_digits = s[i..].trim_start();
    let (ampm, rest) = if let Some(r) = after_digits.strip_prefix("am").or_else(|| after_digits.strip_prefix("a.m.")) {
        (Some(false), r.trim())
    } else if let Some(r) = after_digits.strip_prefix("pm").or_else(|| after_digits.strip_prefix("p.m.")) {
        (Some(true), r.trim())
    } else {
        (None, after_digits.trim())
    };
    if !has_colon && ampm.is_none() {
        return None;
    }
    if m >= 60 {
        return None;
    }
    match ampm {
        Some(false) => {
            if !(1..=12).contains(&h) {
                return None;
            }
            if h == 12 {
                h = 0;
            }
        }
        Some(true) => {
            if !(1..=12).contains(&h) {
                return None;
            }
            if h != 12 {
                h += 12;
            }
        }
        None => {
            if h >= 24 {
                return None;
            }
        }
    }
    Some((h, m, rest))
}

fn split_and_or_to(s: &str) -> Option<(&str, &str)> {
    for sep in [" and ", " & ", " to "] {
        if let Some(idx) = s.find(sep) {
            let a = s[..idx].trim();
            let b = s[idx + sep.len()..].trim();
            if !a.is_empty() && !b.is_empty() {
                return Some((a, b));
            }
        }
    }
    None
}

fn fmt_utc_offset(offset_secs: i64) -> String {
    if offset_secs == 0 {
        return "UTC".to_string();
    }
    let sign = if offset_secs >= 0 { "+" } else { "-" };
    let abs = offset_secs.abs();
    let h = abs / 3600;
    let m = (abs % 3600) / 60;
    if m == 0 {
        format!("UTC{sign}{h}")
    } else {
        format!("UTC{sign}{h}:{m:02}")
    }
}

struct ResolvedZone {
    label: String,
    offset_secs: i64,
}

#[derive(Clone, Copy)]
enum DstRule {
    None,
    Us,
    Eu,
    Au,
    Nz,
}

fn resolve_zone(raw: &str, today_utc: CivilDate) -> Option<ResolvedZone> {
    let key = raw.trim().to_ascii_lowercase();
    // Explicit UTC±H[:MM] / GMT±H[:MM].
    if let Some(rest) = key.strip_prefix("utc").or_else(|| key.strip_prefix("gmt")) {
        let r = rest.trim();
        if r.is_empty() {
            return Some(ResolvedZone {
                label: "UTC".to_string(),
                offset_secs: 0,
            });
        }
        let sign: i64 = if r.starts_with('+') {
            1
        } else if r.starts_with('-') {
            -1
        } else {
            return None;
        };
        let mag = &r[1..];
        let (h, m) = if let Some((hs, ms)) = mag.split_once(':') {
            (hs.parse::<i64>().ok()?, ms.parse::<i64>().ok()?)
        } else {
            (mag.parse::<i64>().ok()?, 0)
        };
        if h > 14 || m >= 60 {
            return None;
        }
        let offset_secs = sign * (h * 3600 + m * 60);
        return Some(ResolvedZone {
            label: fmt_utc_offset(offset_secs),
            offset_secs,
        });
    }

    for &(alias, label, std_mins, dst) in ZONES {
        if alias == key {
            let mins = std_mins + if is_dst(today_utc, dst) { 60 } else { 0 };
            return Some(ResolvedZone {
                label: label.to_string(),
                offset_secs: mins * 60,
            });
        }
    }
    None
}

fn is_dst(d: CivilDate, rule: DstRule) -> bool {
    let y = d.year;
    match rule {
        DstRule::None => false,
        DstRule::Us => {
            // 2nd Sunday of March -> 1st Sunday of November
            let start = nth_sunday(y, 3, 2);
            let end = nth_sunday(y, 11, 1);
            d.to_days() >= start.to_days() && d.to_days() < end.to_days()
        }
        DstRule::Eu => {
            // Last Sunday of March -> Last Sunday of October
            let start = last_sunday(y, 3);
            let end = last_sunday(y, 10);
            d.to_days() >= start.to_days() && d.to_days() < end.to_days()
        }
        DstRule::Au => {
            // 1st Sunday of October -> 1st Sunday of April
            let start = nth_sunday(y, 10, 1);
            let end = nth_sunday(y, 4, 1);
            d.to_days() >= start.to_days() || d.to_days() < end.to_days()
        }
        DstRule::Nz => {
            // Last Sunday of September -> 1st Sunday of April
            let start = last_sunday(y, 9);
            let end = nth_sunday(y, 4, 1);
            d.to_days() >= start.to_days() || d.to_days() < end.to_days()
        }
    }
}

fn nth_sunday(year: i32, month: u32, n: u32) -> CivilDate {
    let first = CivilDate { year, month, day: 1 };
    let off = (7 - first.weekday()) % 7;
    CivilDate {
        year,
        month,
        day: 1 + off + (n - 1) * 7,
    }
}

fn last_sunday(year: i32, month: u32) -> CivilDate {
    let dim = days_in_month(year, month);
    let last = CivilDate {
        year,
        month,
        day: dim,
    };
    CivilDate {
        year,
        month,
        day: dim - last.weekday(),
    }
}

// (lookup alias, badge label, standard UTC offset in minutes, DST rule)
const ZONES: &[(&str, &str, i64, DstRule)] = &[
    // Abbreviations
    ("utc", "UTC", 0, DstRule::None),
    ("gmt", "GMT", 0, DstRule::None),
    ("z", "UTC", 0, DstRule::None),
    ("bst", "BST", 60, DstRule::None),
    ("wet", "WET", 0, DstRule::Eu),
    ("cet", "CET", 60, DstRule::None),
    ("cest", "CEST", 120, DstRule::None),
    ("eet", "EET", 120, DstRule::None),
    ("eest", "EEST", 180, DstRule::None),
    ("est", "EST", -300, DstRule::None),
    ("edt", "EDT", -240, DstRule::None),
    ("et", "ET", -300, DstRule::Us),
    ("cst", "CST", -360, DstRule::None),
    ("cdt", "CDT", -300, DstRule::None),
    ("ct", "CT", -360, DstRule::Us),
    ("mst", "MST", -420, DstRule::None),
    ("mdt", "MDT", -360, DstRule::None),
    ("mt", "MT", -420, DstRule::Us),
    ("pst", "PST", -480, DstRule::None),
    ("pdt", "PDT", -420, DstRule::None),
    ("pt", "PT", -480, DstRule::Us),
    ("akst", "AKST", -540, DstRule::None),
    ("hst", "HST", -600, DstRule::None),
    ("ist", "IST", 330, DstRule::None),
    ("gst", "GST", 240, DstRule::None),
    ("pkst", "PKT", 300, DstRule::None),
    ("pkt", "PKT", 300, DstRule::None),
    ("npt", "NPT", 345, DstRule::None),
    ("ict", "ICT", 420, DstRule::None),
    ("wib", "WIB", 420, DstRule::None),
    ("sgt", "SGT", 480, DstRule::None),
    ("hkt", "HKT", 480, DstRule::None),
    ("myt", "MYT", 480, DstRule::None),
    ("pht", "PHT", 480, DstRule::None),
    ("jst", "JST", 540, DstRule::None),
    ("kst", "KST", 540, DstRule::None),
    ("aest", "AEST", 600, DstRule::None),
    ("aedt", "AEDT", 660, DstRule::None),
    ("acst", "ACST", 570, DstRule::None),
    ("awst", "AWST", 480, DstRule::None),
    ("nzst", "NZST", 720, DstRule::None),
    ("nzdt", "NZDT", 780, DstRule::None),
    ("brt", "BRT", -180, DstRule::None),
    ("art", "ART", -180, DstRule::None),
    ("sast", "SAST", 120, DstRule::None),
    ("msk", "MSK", 180, DstRule::None),
    // North America
    ("new york", "New York", -300, DstRule::Us),
    ("nyc", "New York", -300, DstRule::Us),
    ("manhattan", "New York", -300, DstRule::Us),
    ("boston", "Boston", -300, DstRule::Us),
    ("philadelphia", "Philadelphia", -300, DstRule::Us),
    ("washington", "Washington", -300, DstRule::Us),
    ("dc", "Washington", -300, DstRule::Us),
    ("miami", "Miami", -300, DstRule::Us),
    ("atlanta", "Atlanta", -300, DstRule::Us),
    ("detroit", "Detroit", -300, DstRule::Us),
    ("toronto", "Toronto", -300, DstRule::Us),
    ("montreal", "Montreal", -300, DstRule::Us),
    ("ottawa", "Ottawa", -300, DstRule::Us),
    ("chicago", "Chicago", -360, DstRule::Us),
    ("dallas", "Dallas", -360, DstRule::Us),
    ("houston", "Houston", -360, DstRule::Us),
    ("austin", "Austin", -360, DstRule::Us),
    ("minneapolis", "Minneapolis", -360, DstRule::Us),
    ("new orleans", "New Orleans", -360, DstRule::Us),
    ("mexico city", "Mexico City", -360, DstRule::None),
    ("mexico", "Mexico City", -360, DstRule::None),
    ("winnipeg", "Winnipeg", -360, DstRule::Us),
    ("denver", "Denver", -420, DstRule::Us),
    ("phoenix", "Phoenix", -420, DstRule::None),
    ("salt lake city", "Salt Lake City", -420, DstRule::Us),
    ("calgary", "Calgary", -420, DstRule::Us),
    ("edmonton", "Edmonton", -420, DstRule::Us),
    ("los angeles", "Los Angeles", -480, DstRule::Us),
    ("la", "Los Angeles", -480, DstRule::Us),
    ("san francisco", "San Francisco", -480, DstRule::Us),
    ("sf", "San Francisco", -480, DstRule::Us),
    ("san jose", "San Jose", -480, DstRule::Us),
    ("san diego", "San Diego", -480, DstRule::Us),
    ("seattle", "Seattle", -480, DstRule::Us),
    ("portland", "Portland", -480, DstRule::Us),
    ("las vegas", "Las Vegas", -480, DstRule::Us),
    ("vancouver", "Vancouver", -480, DstRule::Us),
    ("anchorage", "Anchorage", -540, DstRule::Us),
    ("honolulu", "Honolulu", -600, DstRule::None),
    ("hawaii", "Honolulu", -600, DstRule::None),
    ("usa", "New York", -300, DstRule::Us),
    ("us", "New York", -300, DstRule::Us),
    ("canada", "Toronto", -300, DstRule::Us),
    // South America
    ("sao paulo", "São Paulo", -180, DstRule::None),
    ("rio", "Rio de Janeiro", -180, DstRule::None),
    ("brazil", "São Paulo", -180, DstRule::None),
    ("buenos aires", "Buenos Aires", -180, DstRule::None),
    ("argentina", "Buenos Aires", -180, DstRule::None),
    ("santiago", "Santiago", -240, DstRule::None),
    ("chile", "Santiago", -240, DstRule::None),
    ("bogota", "Bogotá", -300, DstRule::None),
    ("colombia", "Bogotá", -300, DstRule::None),
    ("lima", "Lima", -300, DstRule::None),
    ("peru", "Lima", -300, DstRule::None),
    ("caracas", "Caracas", -240, DstRule::None),
    ("montevideo", "Montevideo", -180, DstRule::None),
    // Europe
    ("london", "London", 0, DstRule::Eu),
    ("ldn", "London", 0, DstRule::Eu),
    ("uk", "London", 0, DstRule::Eu),
    ("england", "London", 0, DstRule::Eu),
    ("manchester", "Manchester", 0, DstRule::Eu),
    ("edinburgh", "Edinburgh", 0, DstRule::Eu),
    ("dublin", "Dublin", 0, DstRule::Eu),
    ("ireland", "Dublin", 0, DstRule::Eu),
    ("lisbon", "Lisbon", 0, DstRule::Eu),
    ("portugal", "Lisbon", 0, DstRule::Eu),
    ("reykjavik", "Reykjavík", 0, DstRule::None),
    ("iceland", "Reykjavík", 0, DstRule::None),
    ("paris", "Paris", 60, DstRule::Eu),
    ("france", "Paris", 60, DstRule::Eu),
    ("lyon", "Lyon", 60, DstRule::Eu),
    ("marseille", "Marseille", 60, DstRule::Eu),
    ("berlin", "Berlin", 60, DstRule::Eu),
    ("germany", "Berlin", 60, DstRule::Eu),
    ("munich", "Munich", 60, DstRule::Eu),
    ("hamburg", "Hamburg", 60, DstRule::Eu),
    ("frankfurt", "Frankfurt", 60, DstRule::Eu),
    ("cologne", "Cologne", 60, DstRule::Eu),
    ("amsterdam", "Amsterdam", 60, DstRule::Eu),
    ("netherlands", "Amsterdam", 60, DstRule::Eu),
    ("rotterdam", "Rotterdam", 60, DstRule::Eu),
    ("brussels", "Brussels", 60, DstRule::Eu),
    ("belgium", "Brussels", 60, DstRule::Eu),
    ("madrid", "Madrid", 60, DstRule::Eu),
    ("barcelona", "Barcelona", 60, DstRule::Eu),
    ("spain", "Madrid", 60, DstRule::Eu),
    ("rome", "Rome", 60, DstRule::Eu),
    ("milan", "Milan", 60, DstRule::Eu),
    ("italy", "Rome", 60, DstRule::Eu),
    ("zurich", "Zurich", 60, DstRule::Eu),
    ("geneva", "Geneva", 60, DstRule::Eu),
    ("basel", "Basel", 60, DstRule::Eu),
    ("switzerland", "Zurich", 60, DstRule::Eu),
    ("vienna", "Vienna", 60, DstRule::Eu),
    ("austria", "Vienna", 60, DstRule::Eu),
    ("salzburg", "Salzburg", 60, DstRule::Eu),
    ("prague", "Prague", 60, DstRule::Eu),
    ("czechia", "Prague", 60, DstRule::Eu),
    ("warsaw", "Warsaw", 60, DstRule::Eu),
    ("krakow", "Krakow", 60, DstRule::Eu),
    ("poland", "Warsaw", 60, DstRule::Eu),
    ("budapest", "Budapest", 60, DstRule::Eu),
    ("hungary", "Budapest", 60, DstRule::Eu),
    ("copenhagen", "Copenhagen", 60, DstRule::Eu),
    ("denmark", "Copenhagen", 60, DstRule::Eu),
    ("stockholm", "Stockholm", 60, DstRule::Eu),
    ("sweden", "Stockholm", 60, DstRule::Eu),
    ("oslo", "Oslo", 60, DstRule::Eu),
    ("norway", "Oslo", 60, DstRule::Eu),
    ("zagreb", "Zagreb", 60, DstRule::Eu),
    ("belgrade", "Belgrade", 60, DstRule::Eu),
    ("bratislava", "Bratislava", 60, DstRule::Eu),
    ("helsinki", "Helsinki", 120, DstRule::Eu),
    ("finland", "Helsinki", 120, DstRule::Eu),
    ("athens", "Athens", 120, DstRule::Eu),
    ("greece", "Athens", 120, DstRule::Eu),
    ("bucharest", "Bucharest", 120, DstRule::Eu),
    ("romania", "Bucharest", 120, DstRule::Eu),
    ("sofia", "Sofia", 120, DstRule::Eu),
    ("kyiv", "Kyiv", 120, DstRule::Eu),
    ("kiev", "Kyiv", 120, DstRule::Eu),
    ("ukraine", "Kyiv", 120, DstRule::Eu),
    ("istanbul", "Istanbul", 180, DstRule::None),
    ("ankara", "Ankara", 180, DstRule::None),
    ("turkey", "Istanbul", 180, DstRule::None),
    ("moscow", "Moscow", 180, DstRule::None),
    ("russia", "Moscow", 180, DstRule::None),
    // Middle East & Africa
    ("cairo", "Cairo", 120, DstRule::None),
    ("egypt", "Cairo", 120, DstRule::None),
    ("tel aviv", "Tel Aviv", 120, DstRule::None),
    ("jerusalem", "Jerusalem", 120, DstRule::None),
    ("israel", "Jerusalem", 120, DstRule::None),
    ("johannesburg", "Johannesburg", 120, DstRule::None),
    ("cape town", "Cape Town", 120, DstRule::None),
    ("south africa", "Johannesburg", 120, DstRule::None),
    ("lagos", "Lagos", 60, DstRule::None),
    ("nigeria", "Lagos", 60, DstRule::None),
    ("nairobi", "Nairobi", 180, DstRule::None),
    ("kenya", "Nairobi", 180, DstRule::None),
    ("casablanca", "Casablanca", 60, DstRule::None),
    ("riyadh", "Riyadh", 180, DstRule::None),
    ("saudi arabia", "Riyadh", 180, DstRule::None),
    ("doha", "Doha", 180, DstRule::None),
    ("qatar", "Doha", 180, DstRule::None),
    ("kuwait", "Kuwait", 180, DstRule::None),
    ("baghdad", "Baghdad", 180, DstRule::None),
    ("tehran", "Tehran", 210, DstRule::None),
    ("dubai", "Dubai", 240, DstRule::None),
    ("abu dhabi", "Abu Dhabi", 240, DstRule::None),
    ("uae", "Dubai", 240, DstRule::None),
    ("muscat", "Muscat", 240, DstRule::None),
    // Asia
    ("karachi", "Karachi", 300, DstRule::None),
    ("lahore", "Lahore", 300, DstRule::None),
    ("islamabad", "Islamabad", 300, DstRule::None),
    ("pakistan", "Karachi", 300, DstRule::None),
    ("india", "Kolkata", 330, DstRule::None),
    ("delhi", "Delhi", 330, DstRule::None),
    ("new delhi", "New Delhi", 330, DstRule::None),
    ("mumbai", "Mumbai", 330, DstRule::None),
    ("bombay", "Mumbai", 330, DstRule::None),
    ("bengaluru", "Bengaluru", 330, DstRule::None),
    ("bangalore", "Bengaluru", 330, DstRule::None),
    ("kolkata", "Kolkata", 330, DstRule::None),
    ("calcutta", "Kolkata", 330, DstRule::None),
    ("chennai", "Chennai", 330, DstRule::None),
    ("hyderabad", "Hyderabad", 330, DstRule::None),
    ("pune", "Pune", 330, DstRule::None),
    ("ahmedabad", "Ahmedabad", 330, DstRule::None),
    ("colombo", "Colombo", 330, DstRule::None),
    ("sri lanka", "Colombo", 330, DstRule::None),
    ("kathmandu", "Kathmandu", 345, DstRule::None),
    ("nepal", "Kathmandu", 345, DstRule::None),
    ("dhaka", "Dhaka", 360, DstRule::None),
    ("bangladesh", "Dhaka", 360, DstRule::None),
    ("bangkok", "Bangkok", 420, DstRule::None),
    ("thailand", "Bangkok", 420, DstRule::None),
    ("hanoi", "Hanoi", 420, DstRule::None),
    ("ho chi minh", "Ho Chi Minh City", 420, DstRule::None),
    ("saigon", "Ho Chi Minh City", 420, DstRule::None),
    ("vietnam", "Ho Chi Minh City", 420, DstRule::None),
    ("jakarta", "Jakarta", 420, DstRule::None),
    ("indonesia", "Jakarta", 420, DstRule::None),
    ("bali", "Bali", 480, DstRule::None),
    ("singapore", "Singapore", 480, DstRule::None),
    ("kuala lumpur", "Kuala Lumpur", 480, DstRule::None),
    ("malaysia", "Kuala Lumpur", 480, DstRule::None),
    ("manila", "Manila", 480, DstRule::None),
    ("philippines", "Manila", 480, DstRule::None),
    ("beijing", "Beijing", 480, DstRule::None),
    ("shanghai", "Shanghai", 480, DstRule::None),
    ("shenzhen", "Shenzhen", 480, DstRule::None),
    ("guangzhou", "Guangzhou", 480, DstRule::None),
    ("china", "Shanghai", 480, DstRule::None),
    ("hong kong", "Hong Kong", 480, DstRule::None),
    ("taipei", "Taipei", 480, DstRule::None),
    ("taiwan", "Taipei", 480, DstRule::None),
    ("perth", "Perth", 480, DstRule::None),
    ("tokyo", "Tokyo", 540, DstRule::None),
    ("osaka", "Osaka", 540, DstRule::None),
    ("kyoto", "Kyoto", 540, DstRule::None),
    ("japan", "Tokyo", 540, DstRule::None),
    ("seoul", "Seoul", 540, DstRule::None),
    ("korea", "Seoul", 540, DstRule::None),
    ("south korea", "Seoul", 540, DstRule::None),
    // Oceania
    ("adelaide", "Adelaide", 570, DstRule::Au),
    ("sydney", "Sydney", 600, DstRule::Au),
    ("melbourne", "Melbourne", 600, DstRule::Au),
    ("canberra", "Canberra", 600, DstRule::Au),
    ("brisbane", "Brisbane", 600, DstRule::None),
    ("australia", "Sydney", 600, DstRule::Au),
    ("auckland", "Auckland", 720, DstRule::Nz),
    ("wellington", "Wellington", 720, DstRule::Nz),
    ("new zealand", "Auckland", 720, DstRule::Nz),
    ("nz", "Auckland", 720, DstRule::Nz),
    ("fiji", "Fiji", 720, DstRule::None),
    // IATA Airport Codes
    ("jfk", "New York (JFK)", -300, DstRule::Us),
    ("lga", "New York (LGA)", -300, DstRule::Us),
    ("ewr", "Newark (EWR)", -300, DstRule::Us),
    ("ord", "Chicago (ORD)", -360, DstRule::Us),
    ("dfw", "Dallas (DFW)", -360, DstRule::Us),
    ("den", "Denver (DEN)", -420, DstRule::Us),
    ("lax", "Los Angeles (LAX)", -480, DstRule::Us),
    ("sfo", "San Francisco (SFO)", -480, DstRule::Us),
    ("sea", "Seattle (SEA)", -480, DstRule::Us),
    ("mia", "Miami (MIA)", -300, DstRule::Us),
    ("yyz", "Toronto (YYZ)", -300, DstRule::Us),
    ("yvr", "Vancouver (YVR)", -480, DstRule::Us),
    ("lhr", "London (LHR)", 0, DstRule::Eu),
    ("lgw", "London (LGW)", 0, DstRule::Eu),
    ("cdg", "Paris (CDG)", 60, DstRule::Eu),
    ("ams", "Amsterdam (AMS)", 60, DstRule::Eu),
    ("fra", "Frankfurt (FRA)", 60, DstRule::Eu),
    ("muc", "Munich (MUC)", 60, DstRule::Eu),
    ("zrh", "Zurich (ZRH)", 60, DstRule::Eu),
    ("vie", "Vienna (VIE)", 60, DstRule::Eu),
    ("fco", "Rome (FCO)", 60, DstRule::Eu),
    ("bcn", "Barcelona (BCN)", 60, DstRule::Eu),
    ("dxb", "Dubai (DXB)", 240, DstRule::None),
    ("del", "Delhi (DEL)", 330, DstRule::None),
    ("bom", "Mumbai (BOM)", 330, DstRule::None),
    ("blr", "Bengaluru (BLR)", 330, DstRule::None),
    ("sin", "Singapore (SIN)", 480, DstRule::None),
    ("bkk", "Bangkok (BKK)", 420, DstRule::None),
    ("hkg", "Hong Kong (HKG)", 480, DstRule::None),
    ("pek", "Beijing (PEK)", 480, DstRule::None),
    ("pvg", "Shanghai (PVG)", 480, DstRule::None),
    ("nrt", "Tokyo (NRT)", 540, DstRule::None),
    ("hnd", "Tokyo (HND)", 540, DstRule::None),
    ("icn", "Seoul (ICN)", 540, DstRule::None),
    ("syd", "Sydney (SYD)", 600, DstRule::Au),
    ("mel", "Melbourne (MEL)", 600, DstRule::Au),
    ("akl", "Auckland (AKL)", 720, DstRule::Nz),
];
