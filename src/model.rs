//! Trip data model.
//!
//! A trip stores a start date and, for each stop, how many nights are spent
//! there. Nights are the thing the user controls; every concrete date is
//! derived, so reordering stops or changing a duration can never leave the
//! schedule inconsistent.
//!
//! Travel between stops is an estimate (mode, duration, cost). Wander
//! arranges it around the nights and timezones:
//!
//! - A leg departs on the day the previous stop is left (the trip start date
//!   for the first stop), at a local time: `depart_local`, or 10:00, after a
//!   typical checkout.
//! - Its arrival is worked out in the destination's timezone; the stop starts
//!   on the local arrival date. Arriving in the small hours (before 06:00)
//!   counts as checking in the night before, since a bed is needed for it.
//! - Nights spent travelling are reported separately; they never take nights
//!   away from a stop. Crossing the date line eastwards can make the arrival
//!   date earlier than the departure date ("living a day twice").

use jiff::{SignedDuration, ZonedDateTime};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use time::macros::time;
use time::{Date, Duration, Time};
use uuid::Uuid;

use crate::tz;

/// Version of the on-disk format written by this build.
///
/// - 1: travel times in UTC, no timezones.
/// - 2: timezones for home and each stop; local departure times.
pub const FORMAT_VERSION: u32 = 2;

/// Longest stay accepted for a single stop, which keeps date arithmetic sane.
pub const MAX_NIGHTS: u32 = 3650;

/// Longest travel leg accepted, in minutes (30 days).
pub const MAX_TRAVEL_MINUTES: u32 = 30 * 24 * 60;

/// When a leg leaves, in local time, unless the stop says otherwise.
pub const DEFAULT_DEPART: Time = time!(10:00);

/// Arrivals before this local time check in the night before.
pub const EARLY_ARRIVAL: Time = time!(06:00);

time::serde::format_description!(iso_date, Date, "[year]-[month]-[day]");
time::serde::format_description!(hh_mm, Time, "[hour]:[minute]");

fn utc() -> String {
    "UTC".to_owned()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Trip {
    pub version: u32,
    pub name: String,
    #[serde(with = "iso_date")]
    pub start_date: Date,
    /// Free-form currency label (e.g. "EUR"); all costs share it.
    pub currency: String,
    /// Where the trip starts from, e.g. "Dublin". Free-form label.
    #[serde(default)]
    pub home: String,
    /// IANA timezone the first leg departs in.
    #[serde(default = "utc")]
    pub home_timezone: String,
    pub stops: Vec<Stop>,
    /// Daily costs last entered at each location, kept after its stops are
    /// deleted. Only copied into new stops, never linked to existing ones.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remembered_costs: Vec<DailyCosts>,
}

/// Daily costs remembered for a location. Zero means nothing was entered.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DailyCosts {
    pub place: String,
    /// Tells apart places that share a name, e.g. Portland.
    pub timezone: String,
    pub accommodation_per_night: Decimal,
    pub food_per_day: Decimal,
}

impl DailyCosts {
    fn is_for(&self, place: &str, timezone: &str) -> bool {
        self.timezone == timezone && self.place.trim().to_lowercase() == place.trim().to_lowercase()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Stop {
    /// Stable identity, used for calendar export UIDs.
    pub id: Uuid,
    pub place: String,
    /// IANA timezone of the place, e.g. "Asia/Tokyo".
    #[serde(default = "utc")]
    pub timezone: String,
    pub nights: u32,
    pub accommodation_per_night: Decimal,
    /// Food budget per night spent at the stop.
    pub food_per_day: Decimal,
    /// How the traveller gets *to* this stop. `None` means no travel is
    /// tracked (e.g. the first stop is home, or the move is trivial).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub travel: Option<Travel>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Travel {
    /// Free-form description, e.g. "Flight", "Train", "Bus".
    pub mode: String,
    pub cost: Decimal,
    /// Estimated door-to-door time.
    pub duration_minutes: u32,
    /// Departure in the previous stop's local time; `None` means
    /// [`DEFAULT_DEPART`]. Format 1 stored a UTC time as `depart_utc`; with
    /// format 1's implicit UTC timezones that reads identically.
    #[serde(
        default,
        with = "hh_mm::option",
        alias = "depart_utc",
        skip_serializing_if = "Option::is_none"
    )]
    pub depart_local: Option<Time>,
}

/// When a travel leg leaves and arrives, each in its own local timezone.
#[derive(Debug, Clone, PartialEq)]
pub struct Leg {
    pub depart: ZonedDateTime,
    pub arrive: ZonedDateTime,
}

/// Dates derived for one stop, in the stop's local time.
#[derive(Debug, Clone, PartialEq)]
pub struct StopSchedule {
    /// The leg into this stop.
    pub travel: Option<Leg>,
    /// Date of the first night at the stop (check-in).
    pub arrive: Date,
    /// Date of leaving (check-out): `arrive + nights`.
    pub depart: Date,
    /// Nights spent travelling to this stop. Negative when crossing the date
    /// line eastwards puts the arrival on an earlier date than the departure.
    pub transit_nights: i64,
}

impl StopSchedule {
    /// Dates the traveller spends nights at the stop (check-in up to, not
    /// including, check-out).
    pub fn nights(&self) -> impl Iterator<Item = Date> + use<> {
        dates(self.arrive, self.depart)
    }
}

/// Dates from `start` up to, not including, `end`.
pub fn dates(start: Date, end: Date) -> impl Iterator<Item = Date> {
    let mut day = start;
    std::iter::from_fn(move || {
        (day < end).then(|| {
            let current = day;
            day = day.next_day().unwrap_or(end);
            current
        })
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Costs {
    pub accommodation: Decimal,
    pub food: Decimal,
    pub travel: Decimal,
}

impl Costs {
    pub fn total(&self) -> Decimal {
        self.accommodation + self.food + self.travel
    }
}

impl std::ops::Add for Costs {
    type Output = Costs;

    fn add(self, rhs: Costs) -> Costs {
        Costs {
            accommodation: self.accommodation + rhs.accommodation,
            food: self.food + rhs.food,
            travel: self.travel + rhs.travel,
        }
    }
}

impl Trip {
    pub fn new(name: impl Into<String>, start_date: Date, currency: impl Into<String>) -> Self {
        Trip {
            version: FORMAT_VERSION,
            name: name.into(),
            start_date,
            currency: currency.into(),
            home: String::new(),
            home_timezone: utc(),
            stops: Vec::new(),
            remembered_costs: Vec::new(),
        }
    }

    /// The daily costs remembered for a location, if any.
    pub fn costs_at(&self, place: &str, timezone: &str) -> Option<&DailyCosts> {
        self.remembered_costs
            .iter()
            .find(|c| c.is_for(place, timezone))
    }

    /// Remember daily costs for a location. A zero cost counts as not entered,
    /// so it leaves any remembered value alone.
    pub fn remember_costs(&mut self, costs: DailyCosts) {
        if costs.accommodation_per_night.is_zero() && costs.food_per_day.is_zero() {
            return;
        }
        let known = self
            .remembered_costs
            .iter_mut()
            .find(|c| c.is_for(&costs.place, &costs.timezone));
        let Some(known) = known else {
            self.remembered_costs.push(costs);
            return;
        };
        if !costs.accommodation_per_night.is_zero() {
            known.accommodation_per_night = costs.accommodation_per_night;
        }
        if !costs.food_per_day.is_zero() {
            known.food_per_day = costs.food_per_day;
        }
    }

    /// Remember costs of stops saved before wander remembered them. Costs
    /// already remembered take precedence.
    pub fn remember_existing_costs(&mut self) {
        let known = std::mem::take(&mut self.remembered_costs);
        let from_stops: Vec<_> = self.stops.iter().map(Stop::daily_costs).collect();
        for costs in from_stops.into_iter().chain(known) {
            self.remember_costs(costs);
        }
    }

    /// Derive the dates of every stop, in order.
    pub fn schedule(&self) -> Vec<StopSchedule> {
        let mut checkout = self.start_date;
        let mut from = tz::get_or_utc(&self.home_timezone);
        self.stops
            .iter()
            .map(|stop| {
                let to = tz::get_or_utc(&stop.timezone);
                let travel = stop
                    .travel
                    .as_ref()
                    .and_then(|t| leg(checkout, t, &from, &to));
                let arrive = travel.as_ref().and_then(check_in).unwrap_or(checkout);
                let transit_nights = (arrive - checkout).whole_days();
                let depart = arrive.saturating_add(Duration::days(i64::from(stop.nights)));
                checkout = depart;
                from = to;
                StopSchedule {
                    travel,
                    arrive,
                    depart,
                    transit_nights,
                }
            })
            .collect()
    }

    /// The date the trip ends: leaving the last stop, or the start date.
    pub fn end_date(&self) -> Date {
        self.schedule().last().map_or(self.start_date, |s| s.depart)
    }

    pub fn total_nights(&self) -> u32 {
        self.stops.iter().map(|s| s.nights).sum()
    }

    /// Nights spent travelling (overnight legs), across the whole trip.
    pub fn transit_nights(&self) -> i64 {
        self.schedule()
            .iter()
            .map(|s| s.transit_nights.max(0))
            .sum()
    }

    pub fn costs(&self) -> Costs {
        self.stops
            .iter()
            .map(Stop::costs)
            .fold(Costs::default(), |a, b| a + b)
    }

    /// Where the leg into stop `i` comes from.
    pub fn origin(&self, i: usize) -> &str {
        match i.checked_sub(1) {
            Some(prev) => &self.stops[prev].place,
            None if self.home.trim().is_empty() => "home",
            None => &self.home,
        }
    }
}

/// Work out a leg leaving on `date` in `from` and arriving in `to`.
fn leg(
    date: Date,
    travel: &Travel,
    from: &jiff::tz::TimeZone,
    to: &jiff::tz::TimeZone,
) -> Option<Leg> {
    let local = tz::to_civil(date, travel.depart_local.unwrap_or(DEFAULT_DEPART))?;
    let depart = local.to_zoned_datetime(from.clone()).ok()?;
    let arrive = depart
        .checked_add(SignedDuration::from_mins(i64::from(
            travel.duration_minutes,
        )))
        .ok()?
        .with_time_zone(to.clone());
    Some(Leg { depart, arrive })
}

/// The first night at a stop reached by `leg`: the local arrival date, or the
/// night before if the leg lands in the small hours after travelling through
/// that night.
fn check_in(leg: &Leg) -> Option<Date> {
    let arrival_date = tz::from_civil_date(leg.arrive.date())?;
    let arrival_time = tz::from_civil_time(leg.arrive.time())?;
    let departure_date = tz::from_civil_date(leg.depart.date())?;
    match arrival_date.previous_day() {
        Some(night_before) if arrival_time < EARLY_ARRIVAL && night_before >= departure_date => {
            Some(night_before)
        }
        _ => Some(arrival_date),
    }
}

impl Stop {
    pub fn new(place: impl Into<String>, nights: u32) -> Self {
        Stop {
            id: Uuid::new_v4(),
            place: place.into(),
            timezone: utc(),
            nights,
            accommodation_per_night: Decimal::ZERO,
            food_per_day: Decimal::ZERO,
            travel: None,
        }
    }

    /// A copy of the stop's location and daily costs.
    pub fn daily_costs(&self) -> DailyCosts {
        DailyCosts {
            place: self.place.clone(),
            timezone: self.timezone.clone(),
            accommodation_per_night: self.accommodation_per_night,
            food_per_day: self.food_per_day,
        }
    }

    pub fn costs(&self) -> Costs {
        let nights = Decimal::from(self.nights);
        Costs {
            accommodation: self.accommodation_per_night * nights,
            food: self.food_per_day * nights,
            travel: self.travel.as_ref().map_or(Decimal::ZERO, |t| t.cost),
        }
    }
}

/// Format minutes as e.g. "13h 30m", "45m" or "2h".
pub fn format_duration(minutes: u32) -> String {
    match (minutes / 60, minutes % 60) {
        (0, m) => format!("{m}m"),
        (h, 0) => format!("{h}h"),
        (h, m) => format!("{h}h {m}m"),
    }
}

/// Parse a duration such as "13:30", "13h30", "13h 30m", "2h", "45m" or "1.5"
/// (bare numbers are hours).
pub fn parse_duration(input: &str) -> Option<u32> {
    let s: String = input
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .to_lowercase();
    if s.is_empty() {
        return None;
    }
    if let Some((h, m)) = s.split_once(':') {
        let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
        return (m < 60).then_some(h.checked_mul(60)?.checked_add(m)?);
    }
    if let Some((h, rest)) = s.split_once('h') {
        let hours: u32 = h.parse().ok()?;
        let rest = rest.strip_suffix('m').unwrap_or(rest);
        let mins: u32 = if rest.is_empty() {
            0
        } else {
            rest.parse().ok()?
        };
        return hours.checked_mul(60)?.checked_add(mins);
    }
    if let Some(m) = s.strip_suffix('m') {
        return m.parse().ok();
    }
    let hours: f64 = s.parse().ok()?;
    (hours.is_finite() && hours >= 0.0 && hours < f64::from(u32::MAX) / 60.0)
        .then(|| (hours * 60.0).round() as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal::dec;
    use time::macros::date;

    fn trip_with(start: Date, home_tz: &str, stops: Vec<Stop>) -> Trip {
        let mut trip = Trip::new("Test", start, "EUR");
        trip.home_timezone = home_tz.into();
        trip.stops = stops;
        trip
    }

    fn stop(place: &str, tz: &str, nights: u32) -> Stop {
        let mut s = Stop::new(place, nights);
        s.timezone = tz.into();
        s
    }

    fn by(minutes: u32, depart: Option<Time>) -> Option<Travel> {
        Some(Travel {
            mode: "Flight".into(),
            cost: dec!(100),
            duration_minutes: minutes,
            depart_local: depart,
        })
    }

    fn local(zdt: &ZonedDateTime) -> String {
        zdt.strftime("%Y-%m-%d %H:%M %Z").to_string()
    }

    #[test]
    fn stops_without_travel_follow_on_directly() {
        let trip = trip_with(
            date!(2026 - 03 - 01),
            "UTC",
            vec![Stop::new("A", 3), Stop::new("B", 2)],
        );
        let s = trip.schedule();
        assert_eq!(
            (s[0].arrive, s[0].depart),
            (date!(2026 - 03 - 01), date!(2026 - 03 - 04))
        );
        assert_eq!(
            (s[1].arrive, s[1].depart),
            (date!(2026 - 03 - 04), date!(2026 - 03 - 06))
        );
        assert_eq!(trip.end_date(), date!(2026 - 03 - 06));
        assert_eq!(trip.total_nights(), 5);
        assert_eq!(trip.transit_nights(), 0);
    }

    #[test]
    fn long_haul_east_spends_a_night_in_transit() {
        // Leave Lisbon 10:00 WET on 4 March; 14h 30m later it is 09:30 in Tokyo
        // on the 5th. The night of the 4th is spent travelling.
        let mut tokyo = stop("Tokyo", "Asia/Tokyo", 4);
        tokyo.travel = by(14 * 60 + 30, None);
        let trip = trip_with(
            date!(2027 - 03 - 01),
            "Europe/Lisbon",
            vec![stop("Lisbon", "Europe/Lisbon", 3), tokyo],
        );
        let s = trip.schedule();
        let leg = s[1].travel.as_ref().unwrap();
        assert_eq!(local(&leg.depart), "2027-03-04 10:00 WET");
        assert_eq!(local(&leg.arrive), "2027-03-05 09:30 JST");
        assert_eq!(s[1].arrive, date!(2027 - 03 - 05));
        assert_eq!(s[1].transit_nights, 1);
        assert_eq!(s[1].depart, date!(2027 - 03 - 09));
        // Nights at stops are exactly what the user set; transit is extra.
        assert_eq!(trip.total_nights(), 7);
        assert_eq!(trip.transit_nights(), 1);
    }

    #[test]
    fn small_hours_arrival_checks_in_the_night_before() {
        // Leave Dubai 20:00 on 4 March, 6h flight: 05:00 in Bangkok on the 5th.
        // You need a bed for the night of the 4th, so the stay starts then.
        let mut bangkok = stop("Bangkok", "Asia/Bangkok", 2);
        bangkok.travel = by(6 * 60, Some(time!(20:00)));
        let trip = trip_with(
            date!(2027 - 03 - 01),
            "Asia/Dubai",
            vec![stop("Dubai", "Asia/Dubai", 3), bangkok],
        );
        let s = trip.schedule();
        assert_eq!(
            local(&s[1].travel.as_ref().unwrap().arrive),
            "2027-03-05 05:00 +07"
        );
        assert_eq!(s[1].arrive, date!(2027 - 03 - 04));
        assert_eq!(s[1].transit_nights, 0);
        assert_eq!(s[1].depart, date!(2027 - 03 - 06));
    }

    #[test]
    fn early_morning_departure_does_not_check_in_before_leaving() {
        // Leave at 03:00, land at 04:00 the same day: the night before was
        // spent at the previous stop, so the stay starts on the arrival date.
        let mut b = stop("B", "UTC", 1);
        b.travel = by(60, Some(time!(03:00)));
        let trip = trip_with(date!(2027 - 03 - 01), "UTC", vec![stop("A", "UTC", 2), b]);
        let s = trip.schedule();
        assert_eq!(s[1].arrive, date!(2027 - 03 - 03));
        assert_eq!(s[1].transit_nights, 0);
    }

    #[test]
    fn crossing_the_date_line_eastwards_lives_a_day_twice() {
        // Leave Auckland 01:00 NZDT on 22 March, 12h flight: 17:00 PDT on the
        // 21st in Los Angeles.
        let mut la = stop("Los Angeles", "America/Los_Angeles", 2);
        la.travel = by(12 * 60, Some(time!(01:00)));
        let trip = trip_with(
            date!(2027 - 03 - 20),
            "Pacific/Auckland",
            vec![stop("Auckland", "Pacific/Auckland", 2), la],
        );
        let s = trip.schedule();
        assert_eq!(
            local(&s[1].travel.as_ref().unwrap().arrive),
            "2027-03-21 17:00 PDT"
        );
        assert_eq!(s[1].arrive, date!(2027 - 03 - 21));
        assert_eq!(s[1].transit_nights, -1);
        assert_eq!(s[1].depart, date!(2027 - 03 - 23));
        assert_eq!(trip.transit_nights(), 0);
    }

    #[test]
    fn first_leg_departs_from_home_on_the_start_date() {
        let mut a = stop("A", "Europe/Paris", 1);
        a.travel = by(90, None);
        let trip = trip_with(date!(2027 - 06 - 01), "Europe/Dublin", vec![a]);
        let s = trip.schedule();
        assert_eq!(
            local(&s[0].travel.as_ref().unwrap().depart),
            "2027-06-01 10:00 IST"
        );
        assert_eq!(s[0].arrive, date!(2027 - 06 - 01));
        assert_eq!(trip.origin(0), "home");
    }

    #[test]
    fn reordering_recomputes_dates() {
        let mut trip = trip_with(
            date!(2026 - 03 - 01),
            "UTC",
            vec![Stop::new("A", 3), Stop::new("B", 1)],
        );
        trip.stops.swap(0, 1);
        let s = trip.schedule();
        assert_eq!(trip.stops[0].place, "B");
        assert_eq!(
            (s[1].arrive, s[1].depart),
            (date!(2026 - 03 - 02), date!(2026 - 03 - 05))
        );
    }

    #[test]
    fn nights_iterates_check_in_to_before_check_out() {
        let s = trip_with(date!(2026 - 03 - 01), "UTC", vec![Stop::new("A", 2)]).schedule();
        let nights: Vec<_> = s[0].nights().collect();
        assert_eq!(nights, vec![date!(2026 - 03 - 01), date!(2026 - 03 - 02)]);
    }

    #[test]
    fn costs_sum_per_stop_and_trip() {
        let mut a = Stop::new("A", 3);
        a.accommodation_per_night = dec!(80.50);
        a.food_per_day = dec!(30);
        a.travel = by(60, None);
        let trip = trip_with(date!(2026 - 03 - 01), "UTC", vec![a, Stop::new("B", 2)]);
        let c = trip.costs();
        assert_eq!(c.accommodation, dec!(241.50));
        assert_eq!(c.food, dec!(90));
        assert_eq!(c.travel, dec!(100));
        assert_eq!(c.total(), dec!(431.50));
    }

    #[test]
    fn remembers_costs_by_location() {
        let costs = |place: &str, tz: &str, accommodation, food| DailyCosts {
            place: place.into(),
            timezone: tz.into(),
            accommodation_per_night: accommodation,
            food_per_day: food,
        };
        let (west, east) = ("America/Los_Angeles", "America/New_York");
        let mut trip = trip_with(date!(2026 - 03 - 01), "UTC", vec![]);
        trip.remember_costs(costs("Portland", west, dec!(90), dec!(0)));
        trip.remember_costs(costs("portland ", west, dec!(0), dec!(35)));
        trip.remember_costs(costs("Salem", west, dec!(0), dec!(0)));

        let known = trip.costs_at("PORTLAND", west).unwrap();
        assert_eq!(
            (known.accommodation_per_night, known.food_per_day),
            (dec!(90), dec!(35))
        );
        assert!(trip.costs_at("Portland", east).is_none());
        assert!(trip.costs_at("Salem", west).is_none());
    }

    #[test]
    fn parses_durations() {
        assert_eq!(parse_duration("13:30"), Some(810));
        assert_eq!(parse_duration("13h30"), Some(810));
        assert_eq!(parse_duration("13h 30m"), Some(810));
        assert_eq!(parse_duration("2h"), Some(120));
        assert_eq!(parse_duration("45m"), Some(45));
        assert_eq!(parse_duration("1.5"), Some(90));
        assert_eq!(parse_duration("1:75"), None);
        assert_eq!(parse_duration("soon"), None);
        assert_eq!(parse_duration(""), None);
    }

    #[test]
    fn formats_durations() {
        assert_eq!(format_duration(810), "13h 30m");
        assert_eq!(format_duration(120), "2h");
        assert_eq!(format_duration(45), "45m");
    }

    #[test]
    fn serialises_dates_readably() {
        let mut a = stop("A", "Asia/Tokyo", 1);
        a.travel = by(60, Some(time!(22:05)));
        let json =
            serde_json::to_string(&trip_with(date!(2026 - 03 - 01), "UTC", vec![a])).unwrap();
        assert!(json.contains(r#""start_date":"2026-03-01""#), "{json}");
        assert!(json.contains(r#""depart_local":"22:05""#), "{json}");
        let back: Trip = serde_json::from_str(&json).unwrap();
        assert_eq!(
            back.stops[0].travel.as_ref().unwrap().depart_local,
            Some(time!(22:05))
        );
    }

    #[test]
    fn reads_format_1_files() {
        let json = r#"{"version":1,"name":"Old","start_date":"2026-03-01","currency":"EUR",
            "stops":[{"id":"6f1c0f0e-0000-4000-8000-000000000001","place":"A","nights":2,
            "accommodation_per_night":"10","food_per_day":"5",
            "travel":{"mode":"Flight","cost":"100","depart_utc":"20:00","duration_minutes":600}}]}"#;
        let trip: Trip = serde_json::from_str(json).unwrap();
        assert_eq!(trip.home_timezone, "UTC");
        assert_eq!(trip.stops[0].timezone, "UTC");
        let travel = trip.stops[0].travel.as_ref().unwrap();
        assert_eq!(travel.depart_local, Some(time!(20:00)));
        // 20:00 UTC + 10h lands 06:00 UTC on the 2nd: same as format 1.
        assert_eq!(trip.schedule()[0].arrive, date!(2026 - 03 - 02));
    }
}
