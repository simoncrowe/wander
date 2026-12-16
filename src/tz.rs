//! Timezone helpers: IANA lookups via `jiff`, and conversions between `time`
//! (used for storage and the calendar widget) and `jiff` (used for timezone
//! arithmetic).

use jiff::civil;
use jiff::tz::TimeZone;
use time::{Date, Month, Time};

/// Look up an IANA timezone name such as "Asia/Tokyo". Blank means UTC.
pub fn get(name: &str) -> Option<TimeZone> {
    let name = name.trim();
    if name.is_empty() {
        return Some(TimeZone::UTC);
    }
    TimeZone::get(name).ok()
}

/// Like [`get`], but falls back to UTC for unknown names (e.g. a trip file
/// edited by hand, or a zone removed from the database).
pub fn get_or_utc(name: &str) -> TimeZone {
    get(name).unwrap_or(TimeZone::UTC)
}

/// The IANA name of the computer's own timezone, if it can be found.
pub fn system_name() -> Option<String> {
    TimeZone::try_system()
        .ok()
        .and_then(|tz| tz.iana_name().map(str::to_owned))
}

pub fn to_civil(date: Date, time: Time) -> Option<civil::DateTime> {
    civil::DateTime::new(
        i16::try_from(date.year()).ok()?,
        u8::from(date.month()) as i8,
        date.day() as i8,
        time.hour() as i8,
        time.minute() as i8,
        0,
        0,
    )
    .ok()
}

pub fn from_civil_date(date: civil::Date) -> Option<Date> {
    let month = Month::try_from(u8::try_from(date.month()).ok()?).ok()?;
    Date::from_calendar_date(
        i32::from(date.year()),
        month,
        u8::try_from(date.day()).ok()?,
    )
    .ok()
}

pub fn from_civil_time(time: civil::Time) -> Option<Time> {
    Time::from_hms(
        u8::try_from(time.hour()).ok()?,
        u8::try_from(time.minute()).ok()?,
        u8::try_from(time.second()).ok()?,
    )
    .ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::{date, time};

    #[test]
    fn looks_up_zones() {
        assert!(get("Asia/Tokyo").is_some());
        assert_eq!(get(""), Some(TimeZone::UTC));
        assert!(get("Mars/Olympus_Mons").is_none());
        assert_eq!(get_or_utc("nope"), TimeZone::UTC);
    }

    #[test]
    fn converts_between_crates() {
        let dt = to_civil(date!(2027 - 03 - 04), time!(22:05)).unwrap();
        assert_eq!(dt, civil::date(2027, 3, 4).at(22, 5, 0, 0));
        assert_eq!(from_civil_date(dt.date()), Some(date!(2027 - 03 - 04)));
        assert_eq!(from_civil_time(dt.time()), Some(time!(22:05)));
    }
}
