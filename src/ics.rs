//! iCalendar (RFC 5545) export.
//!
//! Timezone handling:
//! - Stays are all-day events (`VALUE=DATE`). These are "floating": a stay
//!   from the 4th to the 7th shows on those dates in any timezone, which is
//!   what a traveller expects.
//! - Travel legs are written as UTC instants (`...Z`). Calendar apps convert
//!   them to the viewer's local time, so the moment is always correct. Using
//!   `TZID=` parameters instead would oblige us to embed VTIMEZONE
//!   definitions, which strict clients (e.g. Outlook) require. The local
//!   departure and arrival times go in the description instead.

use time::macros::format_description;
use time::{Date, OffsetDateTime, PrimitiveDateTime};

use crate::model::{Trip, format_duration};

pub fn to_ics(trip: &Trip, now: OffsetDateTime) -> String {
    let now = now.to_offset(time::UtcOffset::UTC);
    let stamp = format_utc(PrimitiveDateTime::new(now.date(), now.time()));
    let mut out = String::new();
    line(&mut out, "BEGIN:VCALENDAR");
    line(&mut out, "VERSION:2.0");
    line(&mut out, "PRODID:-//wander//travel planner//EN");
    line(&mut out, "CALSCALE:GREGORIAN");
    line(&mut out, "METHOD:PUBLISH");
    line(&mut out, &format!("X-WR-CALNAME:{}", escape(&trip.name)));

    let schedule = trip.schedule();
    for (i, (stop, sched)) in trip.stops.iter().zip(&schedule).enumerate() {
        if let (Some(travel), Some(leg)) = (&stop.travel, &sched.travel) {
            let from = trip.origin(i);
            let local = "%a %d %b %H:%M %Z";
            let mode = if travel.mode.trim().is_empty() {
                "Travel"
            } else {
                travel.mode.trim()
            };
            line(&mut out, "BEGIN:VEVENT");
            line(&mut out, &format!("UID:{}-travel@wander", stop.id));
            line(&mut out, &format!("DTSTAMP:{stamp}"));
            line(
                &mut out,
                &format!("DTSTART:{}", format_zoned_utc(&leg.depart)),
            );
            line(
                &mut out,
                &format!("DTEND:{}", format_zoned_utc(&leg.arrive)),
            );
            line(
                &mut out,
                &format!(
                    "SUMMARY:{}",
                    escape(&format!("{mode}: {from} → {}", stop.place))
                ),
            );
            line(
                &mut out,
                &format!(
                    "DESCRIPTION:{}",
                    escape(&format!(
                        "{}\nDeparts {} ({from})\nArrives {} ({})\nAbout {}\nCost: {:.2} {}",
                        trip.name,
                        leg.depart.strftime(local),
                        leg.arrive.strftime(local),
                        stop.place,
                        format_duration(travel.duration_minutes),
                        travel.cost,
                        trip.currency
                    ))
                ),
            );
            line(&mut out, "END:VEVENT");
        }

        // A zero-night stop is a same-day visit; show it on that day.
        let end = if sched.depart > sched.arrive {
            sched.depart
        } else {
            sched.arrive.next_day().unwrap_or(sched.arrive)
        };
        let costs = stop.costs();
        line(&mut out, "BEGIN:VEVENT");
        line(&mut out, &format!("UID:{}@wander", stop.id));
        line(&mut out, &format!("DTSTAMP:{stamp}"));
        line(
            &mut out,
            &format!("DTSTART;VALUE=DATE:{}", format_date(sched.arrive)),
        );
        line(&mut out, &format!("DTEND;VALUE=DATE:{}", format_date(end)));
        line(&mut out, &format!("SUMMARY:{}", escape(&stop.place)));
        line(
            &mut out,
            &format!(
                "DESCRIPTION:{}",
                escape(&format!(
                    "{}\n{} night(s)\nAccommodation: {:.2} {cur}\nFood: {:.2} {cur}",
                    trip.name,
                    stop.nights,
                    costs.accommodation,
                    costs.food,
                    cur = trip.currency
                ))
            ),
        );
        line(&mut out, "TRANSP:TRANSPARENT");
        line(&mut out, "END:VEVENT");
    }
    line(&mut out, "END:VCALENDAR");
    out
}

fn format_zoned_utc(zdt: &jiff::ZonedDateTime) -> String {
    zdt.with_time_zone(jiff::tz::TimeZone::UTC)
        .strftime("%Y%m%dT%H%M%SZ")
        .to_string()
}

fn format_date(date: Date) -> String {
    date.format(format_description!("[year][month][day]"))
        .expect("date formats")
}

fn format_utc(dt: PrimitiveDateTime) -> String {
    dt.format(format_description!(
        "[year][month][day]T[hour][minute][second]Z"
    ))
    .expect("datetime formats")
}

/// Escape a TEXT value (RFC 5545 §3.3.11).
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            ';' => out.push_str("\\;"),
            ',' => out.push_str("\\,"),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            c => out.push(c),
        }
    }
    out
}

/// Append a content line, folded at 75 octets without splitting characters
/// (RFC 5545 §3.1), terminated by CRLF.
fn line(out: &mut String, content: &str) {
    let mut width = 0;
    for c in content.chars() {
        let len = c.len_utf8();
        if width + len > 75 {
            out.push_str("\r\n ");
            width = 1;
        }
        out.push(c);
        width += len;
    }
    out.push_str("\r\n");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Stop, Travel};
    use rust_decimal::dec;
    use time::macros::{date, datetime};

    fn sample() -> Trip {
        let mut trip = Trip::new("Pacific, 2026", date!(2026 - 03 - 01), "EUR");
        trip.home = "Sydney".into();
        trip.home_timezone = "Australia/Sydney".into();
        let mut sydney = Stop::new("Sydney", 3);
        sydney.timezone = "Australia/Sydney".into();
        trip.stops.push(sydney);
        let mut la = Stop::new("Los Angeles; CA", 0);
        la.timezone = "America/Los_Angeles".into();
        la.travel = Some(Travel {
            mode: "Flight".into(),
            cost: dec!(950),
            duration_minutes: 14 * 60,
            depart_local: None,
        });
        trip.stops.push(la);
        trip
    }

    #[test]
    fn exports_stays_as_all_day_and_travel_in_utc() {
        let ics = to_ics(&sample(), datetime!(2026 - 01 - 01 12:00 UTC));
        assert!(ics.starts_with("BEGIN:VCALENDAR\r\n"));
        assert!(ics.ends_with("END:VCALENDAR\r\n"));
        assert!(ics.contains("DTSTART;VALUE=DATE:20260301\r\nDTEND;VALUE=DATE:20260304\r\n"));
        // Departs Sydney 10:00 AEDT on 4 March (23:00 UTC on the 3rd), lands
        // 14h later: 13:00 UTC, which is 05:00 on the 4th in Los Angeles.
        assert!(ics.contains("DTSTART:20260303T230000Z\r\nDTEND:20260304T130000Z\r\n"));
        // Zero-night stop still spans its (local) arrival day.
        assert!(ics.contains("DTSTART;VALUE=DATE:20260304\r\nDTEND;VALUE=DATE:20260305\r\n"));
        assert!(ics.contains("SUMMARY:Los Angeles\\; CA\r\n"));
        assert!(ics.contains("X-WR-CALNAME:Pacific\\, 2026\r\n"));
        assert!(ics.contains("DTSTAMP:20260101T120000Z\r\n"));
        assert_eq!(ics.matches("BEGIN:VEVENT").count(), 3);

        let unfolded = ics.replace("\r\n ", "");
        assert!(
            unfolded.contains("Departs Wed 04 Mar 10:00 AEDT (Sydney)"),
            "{unfolded}"
        );
        assert!(
            unfolded.contains("Arrives Wed 04 Mar 05:00 PST (Los Angeles\\; CA)"),
            "{unfolded}"
        );
    }

    #[test]
    fn folds_long_lines_on_character_boundaries() {
        let mut out = String::new();
        let content = format!("SUMMARY:{}", "é".repeat(60));
        line(&mut out, &content);
        for physical in out.split("\r\n").filter(|l| !l.is_empty()) {
            assert!(physical.len() <= 75, "{} octets", physical.len());
        }
        let unfolded = out.replace("\r\n ", "");
        assert_eq!(unfolded, format!("{content}\r\n"));
    }
}
