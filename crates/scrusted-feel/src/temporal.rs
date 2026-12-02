//! Dates, times, date-times and durations: parsing, printing, arithmetic (SPEC 3.3, 3.6).
//!
//! Written for `scrusted-feel` with dsntk's `dsntk-feel-temporal` and `feelin` as references for
//! the formats (SPEC 10.1).

use chrono::{Datelike, Duration, FixedOffset, NaiveDate, NaiveDateTime, NaiveTime, Timelike};
use std::cmp::Ordering;
use std::fmt::{self, Write};

/// A time of day, with an optional offset from UTC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Time {
    /// The time of day.
    pub time: NaiveTime,
    /// `Z` or `+01:00`; None for a local time.
    pub offset: Option<FixedOffset>,
}

/// A date and a time of day, with an optional offset from UTC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DateTime {
    /// The local date and time.
    pub date_time: NaiveDateTime,
    /// `Z` or `+01:00`; None for a local date-time.
    pub offset: Option<FixedOffset>,
}

impl Time {
    /// Seconds since midnight UTC (or local midnight without an offset), for comparing.
    fn key(&self) -> i64 {
        let local = self.time.num_seconds_from_midnight() as i64 * 1_000_000_000 + self.time.nanosecond() as i64;
        local - self.offset.map(|o| o.local_minus_utc() as i64 * 1_000_000_000).unwrap_or(0)
    }

    /// Compares two times; None when one has an offset and the other does not.
    pub fn compare(&self, other: &Time) -> Option<Ordering> {
        if self.offset.is_some() != other.offset.is_some() {
            return None;
        }
        Some(self.key().cmp(&other.key()))
    }
}

impl DateTime {
    /// The instant, when there is an offset; else the local time read as UTC.
    pub fn utc(&self) -> NaiveDateTime {
        match self.offset {
            Some(o) => self.date_time.checked_sub_signed(Duration::seconds(o.local_minus_utc() as i64)).unwrap_or(self.date_time),
            None => self.date_time,
        }
    }

    /// Compares two date-times; None when one has an offset and the other does not.
    pub fn compare(&self, other: &DateTime) -> Option<Ordering> {
        if self.offset.is_some() != other.offset.is_some() {
            return None;
        }
        Some(self.utc().cmp(&other.utc()))
    }
}

fn parse_offset(text: &str) -> Option<Option<FixedOffset>> {
    if text.is_empty() {
        return Some(None);
    }
    if text == "Z" || text == "z" {
        return Some(FixedOffset::east_opt(0));
    }
    let sign = match text.as_bytes()[0] {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    let rest = &text[1..];
    let parts: Vec<&str> = rest.split(':').collect();
    if !(2..=3).contains(&parts.len()) || parts.iter().any(|p| p.len() != 2 || !p.bytes().all(|b| b.is_ascii_digit())) {
        return None;
    }
    let h: i32 = parts[0].parse().ok()?;
    let m: i32 = parts[1].parse().ok()?;
    let s: i32 = parts.get(2).map(|s| s.parse().unwrap_or(99)).unwrap_or(0);
    if h > 18 || m > 59 || s > 59 {
        return None;
    }
    Some(FixedOffset::east_opt(sign * (h * 3600 + m * 60 + s)))
}

/// Reads `2026-11-25`.
pub fn parse_date(text: &str) -> Option<NaiveDate> {
    // a year of more than four digits, or before year 0: -262143-01-01
    if text.len() > 10 || text.starts_with('-') {
        let (sign, rest) = match text.strip_prefix('-') {
            Some(r) => (-1, r),
            None => (1, text.strip_prefix('+').unwrap_or(text)),
        };
        let mut parts = rest.split('-');
        let (y, m, d) = (parts.next()?, parts.next()?, parts.next()?);
        if parts.next().is_some()
            || y.len() < 4
            || m.len() != 2
            || d.len() != 2
            || !(y.chars().chain(m.chars()).chain(d.chars())).all(|c| c.is_ascii_digit())
        {
            return None;
        }
        return NaiveDate::from_ymd_opt(sign * y.parse::<i32>().ok()?, m.parse().ok()?, d.parse().ok()?);
    }
    let bytes = text.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    if !text.chars().enumerate().all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit()) {
        return None;
    }
    NaiveDate::parse_from_str(text, "%Y-%m-%d").ok()
}

struct Clock(NaiveTime, bool);

impl Clock {
    fn starts_with_midnight_24(&self) -> bool {
        self.1
    }
}

fn split_clock(text: &str) -> Option<(Clock, Option<FixedOffset>)> {
    // HH:MM:SS(.f)? then an offset
    let bytes = text.as_bytes();
    if bytes.len() < 8 || bytes[2] != b':' || bytes[5] != b':' {
        return None;
    }
    let mut end = 8;
    if bytes.len() > 8 && bytes[8] == b'.' {
        end = 9;
        while end < bytes.len() && bytes[end].is_ascii_digit() {
            end += 1;
        }
        if end == 9 {
            return None;
        }
    }
    let clock = &text[..end];
    if !clock.chars().enumerate().all(|(i, c)| i == 2 || i == 5 || i == 8 || c.is_ascii_digit()) {
        return None;
    }
    let h: u32 = clock[0..2].parse().ok()?;
    let m: u32 = clock[3..5].parse().ok()?;
    let s: u32 = clock[6..8].parse().ok()?;
    let nanos: u32 = if end > 9 {
        let digits = &clock[9..end.min(18)];
        format!("{digits:0<9}").parse().ok()?
    } else {
        0
    };
    // 24:00:00 is midnight
    let midnight = h == 24 && m == 0 && s == 0 && nanos == 0;
    let time = if midnight { NaiveTime::from_hms_opt(0, 0, 0)? } else { NaiveTime::from_hms_nano_opt(h, m, s, nanos)? };
    let offset = parse_offset(&text[end..])?;
    Some((Clock(time, midnight), offset))
}

fn split_time(text: &str) -> Option<(NaiveTime, Option<FixedOffset>)> {
    split_clock(text).map(|(c, o)| (c.0, o))
}

/// Reads `14:30:00`, `14:30:00.5`, `14:30:00Z`, `14:30:00+01:00`.
pub fn parse_time(text: &str) -> Option<Time> {
    let (time, offset) = split_time(text)?;
    Some(Time { time, offset })
}

/// Reads `2026-11-25T14:30:00` with an optional offset; a date alone is its midnight.
pub fn parse_date_time(text: &str) -> Option<DateTime> {
    match text.split_once('T') {
        Some((date, time)) => {
            let date = parse_date(date)?;
            let (time, offset) = split_clock(time)?;
            // 24:00:00 is the midnight that ends the day
            let date = if time.starts_with_midnight_24() { date.succ_opt()? } else { date };
            Some(DateTime { date_time: date.and_time(time.0), offset })
        }
        None => {
            let date = parse_date(text)?;
            Some(DateTime { date_time: date.and_hms_opt(0, 0, 0)?, offset: None })
        }
    }
}

/// A duration as read: days and time, or years and months.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ParsedDuration {
    /// `P1DT12H`
    DayTime(Duration),
    /// `P1Y2M`, in months.
    YearMonth(i64),
}

/// Reads `P1DT12H`, `-P2M`, `PT0.5S`.
pub fn parse_duration(text: &str) -> Option<ParsedDuration> {
    let (negative, rest) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let rest = rest.strip_prefix('P')?;
    let (date_part, time_part) = match rest.split_once('T') {
        Some((d, t)) => (d, Some(t)),
        None => (rest, None),
    };
    let mut years = 0i64;
    let mut months = 0i64;
    let mut days = 0i64;
    let mut seen_ym = false;
    let mut seen_dt = false;
    let mut order = 0;
    let mut number = String::new();
    for c in date_part.chars() {
        if c.is_ascii_digit() {
            number.push(c);
            continue;
        }
        if number.is_empty() {
            return None;
        }
        let n: i64 = number.parse().ok()?;
        number.clear();
        let rank = match c {
            'Y' => {
                years = n;
                seen_ym = true;
                1
            }
            'M' => {
                months = n;
                seen_ym = true;
                2
            }
            'W' => {
                days += n * 7;
                seen_dt = true;
                3
            }
            'D' => {
                days += n;
                seen_dt = true;
                4
            }
            _ => return None,
        };
        if rank <= order {
            return None;
        }
        order = rank;
    }
    if !number.is_empty() {
        return None;
    }
    let mut nanos: i128 = 0;
    if let Some(time) = time_part {
        let mut order = 0;
        for c in time.chars() {
            if c.is_ascii_digit() || c == '.' {
                number.push(c);
                continue;
            }
            if number.is_empty() {
                return None;
            }
            let (rank, unit): (i32, i128) = match c {
                'H' => (1, 3_600_000_000_000),
                'M' => (2, 60_000_000_000),
                'S' => (3, 1_000_000_000),
                _ => return None,
            };
            if rank <= order {
                return None;
            }
            order = rank;
            if let Some((whole, frac)) = number.split_once('.') {
                if rank != 3 || frac.is_empty() || whole.is_empty() {
                    return None;
                }
                let whole: i128 = whole.parse().ok()?;
                let frac9 = format!("{:0<9}", &frac[..frac.len().min(9)]);
                let frac: i128 = frac9.parse().ok()?;
                nanos += whole * unit + frac;
            } else {
                let n: i128 = number.parse().ok()?;
                nanos += n * unit;
            }
            number.clear();
            seen_dt = true;
        }
        if !number.is_empty() {
            return None;
        }
    }
    if seen_ym && seen_dt {
        return None;
    }
    if !seen_ym && !seen_dt {
        return None;
    }
    let sign = if negative { -1 } else { 1 };
    if seen_ym {
        return Some(ParsedDuration::YearMonth(sign * (years * 12 + months)));
    }
    let total = days as i128 * 86_400_000_000_000 + nanos;
    let total = i64::try_from(sign as i128 * total).ok()?;
    Some(ParsedDuration::DayTime(Duration::nanoseconds(total)))
}

/// Prints a date as FEEL does: `2026-11-25`.
pub fn format_date(date: &NaiveDate) -> String {
    let y = date.year();
    if (0..=9999).contains(&y) {
        format!("{:04}-{:02}-{:02}", y, date.month(), date.day())
    } else if y < 0 {
        format!("-{:04}-{:02}-{:02}", -y, date.month(), date.day())
    } else {
        format!("{y}-{:02}-{:02}", date.month(), date.day())
    }
}

fn format_offset(offset: &FixedOffset, out: &mut String) {
    let secs = offset.local_minus_utc();
    if secs == 0 {
        out.push('Z');
        return;
    }
    let sign = if secs < 0 { '-' } else { '+' };
    let secs = secs.abs();
    let _ = write!(out, "{}{:02}:{:02}", sign, secs / 3600, (secs % 3600) / 60);
    if secs % 60 != 0 {
        let _ = write!(out, ":{:02}", secs % 60);
    }
}

fn format_clock(time: &NaiveTime, out: &mut String) {
    let _ = write!(out, "{:02}:{:02}:{:02}", time.hour(), time.minute(), time.second());
    let nanos = time.nanosecond() % 1_000_000_000;
    if nanos > 0 {
        let digits = format!("{nanos:09}");
        out.push('.');
        out.push_str(digits.trim_end_matches('0'));
    }
}

/// Prints a time: `14:30:00`, `14:30:00Z`.
pub fn format_time(time: &Time) -> String {
    let mut out = String::new();
    format_clock(&time.time, &mut out);
    if let Some(o) = &time.offset {
        format_offset(o, &mut out);
    }
    out
}

/// Prints a date-time: `2026-11-25T14:30:00`.
pub fn format_date_time(dt: &DateTime) -> String {
    let mut out = format_date(&dt.date_time.date());
    out.push('T');
    format_clock(&dt.date_time.time(), &mut out);
    if let Some(o) = &dt.offset {
        format_offset(o, &mut out);
    }
    out
}

/// Prints a days-and-time duration: `P1DT12H`, `PT0S`.
pub fn format_day_time(d: &Duration) -> String {
    let total = d.num_nanoseconds().map(|n| n as i128).unwrap_or_else(|| d.num_seconds() as i128 * 1_000_000_000);
    if total == 0 {
        return "PT0S".into();
    }
    let mut out = String::new();
    if total < 0 {
        out.push('-');
    }
    let total = total.abs();
    let day = 86_400_000_000_000i128;
    let days = total / day;
    let rest = total % day;
    let hours = rest / 3_600_000_000_000;
    let minutes = (rest % 3_600_000_000_000) / 60_000_000_000;
    let nanos = rest % 60_000_000_000;
    out.push('P');
    if days > 0 {
        let _ = write!(out, "{days}D");
    }
    if hours > 0 || minutes > 0 || nanos > 0 {
        out.push('T');
        if hours > 0 {
            let _ = write!(out, "{hours}H");
        }
        if minutes > 0 {
            let _ = write!(out, "{minutes}M");
        }
        if nanos > 0 {
            let secs = nanos / 1_000_000_000;
            let frac = nanos % 1_000_000_000;
            if frac > 0 {
                let digits = format!("{frac:09}");
                let _ = write!(out, "{secs}.{}S", digits.trim_end_matches('0'));
            } else {
                let _ = write!(out, "{secs}S");
            }
        }
    }
    out
}

/// Prints a years-and-months duration: `P1Y2M`, `P0M`.
pub fn format_year_month(months: i64) -> String {
    if months == 0 {
        return "P0M".into();
    }
    let mut out = String::new();
    if months < 0 {
        out.push('-');
    }
    let m = months.abs();
    out.push('P');
    if m / 12 > 0 {
        let _ = write!(out, "{}Y", m / 12);
    }
    if m % 12 > 0 {
        let _ = write!(out, "{}M", m % 12);
    }
    out
}

/// Adds months to a date, keeping the day within the month.
pub fn add_months(date: NaiveDate, months: i64) -> Option<NaiveDate> {
    if months >= 0 {
        date.checked_add_months(chrono::Months::new(u32::try_from(months).ok()?))
    } else {
        date.checked_sub_months(chrono::Months::new(u32::try_from(-months).ok()?))
    }
}

/// The whole months from one date to another, as `years and months duration` counts them.
pub fn months_between(from: NaiveDate, to: NaiveDate) -> i64 {
    let mut months = (to.year() as i64 - from.year() as i64) * 12 + (to.month() as i64 - from.month() as i64);
    if months > 0 && to.day() < from.day() {
        months -= 1;
    } else if months < 0 && to.day() > from.day() {
        months += 1;
    }
    months
}

/// The names FEEL gives the days of the week, Monday first.
pub const WEEKDAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];

/// The names of the months, January first.
pub const MONTHS: [&str; 12] =
    ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

/// A wrapper that prints any temporal value.
pub struct Show<'a, T>(pub &'a T);

impl fmt::Display for Show<'_, NaiveDate> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&format_date(self.0))
    }
}
