//! Application state and key handling, independent of the terminal.

use std::str::FromStr;

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::widgets::{ListState, TableState};
use rust_decimal::Decimal;
use time::macros::format_description;
use time::{Date, OffsetDateTime, Time};

use crate::form::{Field, Form, FormEvent};
use crate::ics;
use crate::model::{
    MAX_NIGHTS, MAX_TRAVEL_MINUTES, Stop, Travel, Trip, format_duration, parse_duration,
};
use crate::storage::{Store, TripEntry};
use crate::tz;

pub struct App {
    pub store: Store,
    pub screen: Screen,
    pub modal: Option<Modal>,
    pub status: Option<Status>,
    pub quit: bool,
    /// The date treated as "today" (new trip default, calendar highlight).
    pub today: Date,
}

pub enum Screen {
    Picker(Picker),
    Trip(TripView),
}

pub struct Picker {
    pub entries: Vec<TripEntry>,
    /// Row 0 is "New trip"; row `i + 1` is `entries[i]`.
    pub list: ListState,
}

pub struct TripView {
    pub id: String,
    pub trip: Trip,
    pub table: TableState,
    /// Months to scroll the calendar away from the selected stop.
    pub month_offset: i32,
}

pub enum Modal {
    NewTrip(Form),
    EditTrip(Form),
    Stop { index: Option<usize>, form: Form },
    Confirm { message: String, action: Confirm },
}

pub enum Confirm {
    DeleteTrip(String),
    DeleteStop(usize),
}

pub struct Status {
    pub message: String,
    pub error: bool,
}

// Field indices of the trip form.
const TRIP_NAME: usize = 0;
const TRIP_START: usize = 1;
const TRIP_CURRENCY: usize = 2;
const TRIP_HOME: usize = 3;
const TRIP_HOME_ZONE: usize = 4;

// Field indices of the stop form.
const STOP_PLACE: usize = 0;
const STOP_ZONE: usize = 1;
const STOP_NIGHTS: usize = 2;
const STOP_ACCOMMODATION: usize = 3;
const STOP_FOOD: usize = 4;
const STOP_MODE: usize = 5;
const STOP_DURATION: usize = 6;
const STOP_TRAVEL_COST: usize = 7;
const STOP_DEPART: usize = 8;

/// Trip fields edited by the trip form.
struct TripDetails {
    name: String,
    start_date: Date,
    currency: String,
    home: String,
    home_timezone: String,
}

impl TripDetails {
    fn apply(self, trip: &mut Trip) {
        trip.name = self.name;
        trip.start_date = self.start_date;
        trip.currency = self.currency;
        trip.home = self.home;
        trip.home_timezone = self.home_timezone;
    }
}

impl App {
    pub fn new(store: Store, today: Date) -> Self {
        let mut app = App {
            store,
            screen: Screen::Picker(Picker {
                entries: Vec::new(),
                list: ListState::default(),
            }),
            modal: None,
            status: None,
            quit: false,
            today,
        };
        app.show_picker(None);
        app
    }

    fn info(&mut self, message: impl Into<String>) {
        self.status = Some(Status {
            message: message.into(),
            error: false,
        });
    }

    fn error(&mut self, message: impl Into<String>) {
        self.status = Some(Status {
            message: message.into(),
            error: true,
        });
    }

    /// Switch to the trip picker, selecting `select_id` if given.
    fn show_picker(&mut self, select_id: Option<&str>) {
        let entries = match self.store.list() {
            Ok(entries) => entries,
            Err(e) => {
                self.error(format!("{e:#}"));
                Vec::new()
            }
        };
        let row = select_id
            .and_then(|id| entries.iter().position(|e| e.id == id))
            .map_or(if entries.is_empty() { 0 } else { 1 }, |i| i + 1);
        self.screen = Screen::Picker(Picker {
            entries,
            list: ListState::default().with_selected(Some(row)),
        });
    }

    fn show_trip(&mut self, id: String, mut trip: Trip) {
        trip.remember_existing_costs();
        let selected = (!trip.stops.is_empty()).then_some(0);
        self.screen = Screen::Trip(TripView {
            id,
            trip,
            table: TableState::default().with_selected(selected),
            month_offset: 0,
        });
    }

    pub fn handle_key(&mut self, key: KeyEvent) {
        if key.kind != KeyEventKind::Press {
            return;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            self.quit = true;
            return;
        }
        self.status = None;
        if let Some(modal) = self.modal.take() {
            self.modal = self.handle_modal(modal, key);
            return;
        }
        match self.screen {
            Screen::Picker(_) => self.handle_picker_key(key),
            Screen::Trip(_) => self.handle_trip_key(key),
        }
    }

    fn handle_picker_key(&mut self, key: KeyEvent) {
        let Screen::Picker(picker) = &mut self.screen else {
            return;
        };
        let rows = picker.entries.len() + 1;
        let row = picker.list.selected().unwrap_or(0).min(rows - 1);
        match key.code {
            KeyCode::Char('q') | KeyCode::Esc => self.quit = true,
            KeyCode::Up | KeyCode::Char('k') => picker.list.select(Some(row.saturating_sub(1))),
            KeyCode::Down | KeyCode::Char('j') => picker.list.select(Some((row + 1).min(rows - 1))),
            KeyCode::Char('n') => self.modal = Some(Modal::NewTrip(trip_form(self.today, None))),
            KeyCode::Enter if row == 0 => {
                self.modal = Some(Modal::NewTrip(trip_form(self.today, None)))
            }
            KeyCode::Enter => {
                let entry = &picker.entries[row - 1];
                match &entry.trip {
                    Ok(trip) => {
                        let (id, trip) = (entry.id.clone(), trip.clone());
                        self.show_trip(id, trip);
                    }
                    Err(e) => {
                        let message = format!("Cannot open {}: {e}", entry.id);
                        self.error(message);
                    }
                }
            }
            KeyCode::Char('d') if row > 0 => {
                let entry = &picker.entries[row - 1];
                let name = entry
                    .trip
                    .as_ref()
                    .map_or(entry.id.as_str(), |t| t.name.as_str());
                self.modal = Some(Modal::Confirm {
                    message: format!("Delete trip \"{name}\"? This removes its file."),
                    action: Confirm::DeleteTrip(entry.id.clone()),
                });
            }
            _ => {}
        }
    }

    fn handle_trip_key(&mut self, key: KeyEvent) {
        let Screen::Trip(view) = &mut self.screen else {
            return;
        };
        let len = view.trip.stops.len();
        let selected = view.table.selected().filter(|&i| i < len);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let mut changed = false;
        match key.code {
            KeyCode::Char('q') | KeyCode::Esc => {
                let id = view.id.clone();
                self.show_picker(Some(&id));
                return;
            }
            KeyCode::Up if shift => changed = move_stop(view, selected, -1),
            KeyCode::Down if shift => changed = move_stop(view, selected, 1),
            KeyCode::Char('K') => changed = move_stop(view, selected, -1),
            KeyCode::Char('J') => changed = move_stop(view, selected, 1),
            KeyCode::Up | KeyCode::Char('k') if len > 0 => {
                view.table
                    .select(Some(selected.map_or(0, |i| i.saturating_sub(1))));
                view.month_offset = 0;
            }
            KeyCode::Down | KeyCode::Char('j') if len > 0 => {
                view.table
                    .select(Some(selected.map_or(0, |i| (i + 1).min(len - 1))));
                view.month_offset = 0;
            }
            KeyCode::Home | KeyCode::Char('g') if len > 0 => {
                view.table.select(Some(0));
                view.month_offset = 0;
            }
            KeyCode::End | KeyCode::Char('G') if len > 0 => {
                view.table.select(Some(len - 1));
                view.month_offset = 0;
            }
            KeyCode::Char('[') => view.month_offset -= 1,
            KeyCode::Char(']') => view.month_offset += 1,
            KeyCode::Char('+') | KeyCode::Char('=') => {
                if let Some(i) = selected {
                    let stop = &mut view.trip.stops[i];
                    stop.nights = (stop.nights + 1).min(MAX_NIGHTS);
                    changed = true;
                }
            }
            KeyCode::Char('-') | KeyCode::Char('_') => {
                if let Some(i) = selected {
                    let stop = &mut view.trip.stops[i];
                    stop.nights = stop.nights.saturating_sub(1);
                    changed = true;
                }
            }
            KeyCode::Char('a') | KeyCode::Char('o') => {
                self.modal = Some(Modal::Stop {
                    index: None,
                    form: stop_form(None),
                });
            }
            KeyCode::Char('e') | KeyCode::Enter => {
                if let Some(i) = selected {
                    let form = stop_form(Some(&view.trip.stops[i]));
                    self.modal = Some(Modal::Stop {
                        index: Some(i),
                        form,
                    });
                }
            }
            KeyCode::Char('d') | KeyCode::Delete => {
                if let Some(i) = selected {
                    self.modal = Some(Modal::Confirm {
                        message: format!("Delete stop \"{}\"?", view.trip.stops[i].place),
                        action: Confirm::DeleteStop(i),
                    });
                }
            }
            KeyCode::Char('t') => {
                let form = trip_form(self.today, Some(&view.trip));
                self.modal = Some(Modal::EditTrip(form));
            }
            KeyCode::Char('x') => self.export(),
            _ => {}
        }
        if changed {
            self.save_current();
        }
    }

    fn handle_modal(&mut self, mut modal: Modal, key: KeyEvent) -> Option<Modal> {
        let is_new = matches!(modal, Modal::NewTrip(_));
        match &mut modal {
            Modal::Confirm { action, .. } => {
                match key.code {
                    KeyCode::Char('y') | KeyCode::Char('Y') => match action {
                        Confirm::DeleteTrip(id) => {
                            match self.store.delete(id) {
                                Ok(()) => self.info("Trip deleted"),
                                Err(e) => self.error(format!("{e:#}")),
                            }
                            self.show_picker(None);
                        }
                        Confirm::DeleteStop(i) => {
                            if let Screen::Trip(view) = &mut self.screen {
                                let i = *i;
                                view.trip.stops.remove(i);
                                let len = view.trip.stops.len();
                                view.table.select((len > 0).then(|| i.min(len - 1)));
                                self.save_current();
                            }
                        }
                    },
                    KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => {}
                    _ => return Some(modal),
                }
                None
            }
            Modal::NewTrip(form) | Modal::EditTrip(form) => match form.handle_key(key) {
                FormEvent::None => Some(modal),
                FormEvent::Cancel => None,
                FormEvent::Submit => {
                    let Some(details) = parse_trip_form(form) else {
                        return Some(modal);
                    };
                    if is_new {
                        let id = self.store.new_id(&details.name);
                        let mut trip = Trip::new("", details.start_date, "");
                        details.apply(&mut trip);
                        if let Err(e) = self.store.save(&id, &trip) {
                            form.error = Some(format!("{e:#}"));
                            return Some(modal);
                        }
                        self.show_trip(id, trip);
                        self.info("Trip created. Press a to add the first stop.");
                    } else if let Screen::Trip(view) = &mut self.screen {
                        details.apply(&mut view.trip);
                        view.month_offset = 0;
                        self.save_current();
                    }
                    None
                }
            },
            Modal::Stop { index, form } => match form.handle_key(key) {
                FormEvent::None => {
                    if index.is_none()
                        && let Screen::Trip(view) = &self.screen
                    {
                        suggest_costs(form, &view.trip);
                    }
                    Some(modal)
                }
                FormEvent::Cancel => None,
                FormEvent::Submit => {
                    let Screen::Trip(view) = &mut self.screen else {
                        return None;
                    };
                    let existing = index.map(|i| view.trip.stops[i].clone());
                    let Some(stop) = parse_stop_form(form, existing.clone()) else {
                        return Some(modal);
                    };
                    // Editing something else about a stop mustn't replace
                    // costs entered more recently at another one.
                    let costs = stop.daily_costs();
                    if existing.is_none_or(|old| old.daily_costs() != costs) {
                        view.trip.remember_costs(costs);
                    }
                    let at = match *index {
                        Some(i) => {
                            view.trip.stops[i] = stop;
                            i
                        }
                        None => {
                            // Insert after the selected stop, or at the end.
                            let at = view.table.selected().map_or(view.trip.stops.len(), |i| {
                                (i + 1).min(view.trip.stops.len())
                            });
                            view.trip.stops.insert(at, stop);
                            at
                        }
                    };
                    view.table.select(Some(at));
                    view.month_offset = 0;
                    self.save_current();
                    None
                }
            },
        }
    }

    /// Save the open trip, reporting any failure in the status line.
    fn save_current(&mut self) {
        let Screen::Trip(view) = &self.screen else {
            return;
        };
        if let Err(e) = self.store.save(&view.id, &view.trip) {
            self.error(format!("Save failed: {e:#}"));
        }
    }

    fn export(&mut self) {
        let Screen::Trip(view) = &self.screen else {
            return;
        };
        let ics = ics::to_ics(&view.trip, OffsetDateTime::now_utc());
        match self.store.write_export(&view.id, &ics) {
            Ok(path) => self.info(format!("Exported calendar to {}", path.display())),
            Err(e) => self.error(format!("Export failed: {e:#}")),
        }
    }
}

/// Move the selected stop by `delta` places. Returns whether anything moved.
fn move_stop(view: &mut TripView, selected: Option<usize>, delta: isize) -> bool {
    let Some(i) = selected else { return false };
    let Some(j) = i
        .checked_add_signed(delta)
        .filter(|&j| j < view.trip.stops.len())
    else {
        return false;
    };
    view.trip.stops.swap(i, j);
    view.table.select(Some(j));
    view.month_offset = 0;
    true
}

fn trip_form(today: Date, trip: Option<&Trip>) -> Form {
    let fmt = format_description!("[year]-[month]-[day]");
    let (title, name, start, currency, home, home_zone) = match trip {
        Some(t) => (
            "Trip details",
            t.name.clone(),
            t.start_date,
            t.currency.clone(),
            t.home.clone(),
            t.home_timezone.clone(),
        ),
        None => (
            "New trip",
            String::new(),
            today,
            "EUR".to_owned(),
            String::new(),
            tz::system_name().unwrap_or_else(|| "UTC".to_owned()),
        ),
    };
    Form::new(
        title,
        vec![
            Field::new("Name", "e.g. Round the world 2027", name),
            Field::new(
                "Start date",
                "YYYY-MM-DD",
                start.format(fmt).unwrap_or_default(),
            ),
            Field::new("Currency", "e.g. EUR, USD", currency),
            Field::new("Starting from", "e.g. Dublin (optional)", home),
            Field::new("Home time zone", "e.g. Europe/Dublin", home_zone),
        ],
    )
    .with_zone_lookup(TRIP_HOME, TRIP_HOME_ZONE)
}

/// An amount as form text; zero is left blank.
fn money(d: Decimal) -> String {
    if d.is_zero() {
        String::new()
    } else {
        d.normalize().to_string()
    }
}

/// Fill in the daily costs remembered for the location in a new stop's form,
/// or clear them again if the location no longer matches.
fn suggest_costs(form: &mut Form, trip: &Trip) {
    let (accommodation, food) = trip
        .costs_at(form.value(STOP_PLACE), form.value(STOP_ZONE))
        .map_or_else(Default::default, |c| {
            (money(c.accommodation_per_night), money(c.food_per_day))
        });
    form.suggest(STOP_ACCOMMODATION, &accommodation);
    form.suggest(STOP_FOOD, &food);
}

fn stop_form(stop: Option<&Stop>) -> Form {
    let travel = stop.and_then(|s| s.travel.as_ref());
    let depart = travel
        .and_then(|t| t.depart_local)
        .and_then(|t| t.format(format_description!("[hour]:[minute]")).ok())
        .unwrap_or_default();
    Form::new(
        if stop.is_some() {
            "Edit stop"
        } else {
            "New stop"
        },
        vec![
            Field::new(
                "Place",
                "e.g. Kyoto",
                stop.map_or(String::new(), |s| s.place.clone()),
            ),
            Field::new(
                "Time zone",
                "found from the place, or e.g. Asia/Tokyo",
                stop.map_or(String::new(), |s| s.timezone.clone()),
            ),
            Field::new(
                "Nights",
                "number of nights",
                stop.map_or("1".to_owned(), |s| s.nights.to_string()),
            ),
            Field::new(
                "Accommodation / night",
                "0",
                stop.map_or(String::new(), |s| money(s.accommodation_per_night)),
            ),
            Field::new(
                "Food / day",
                "0",
                stop.map_or(String::new(), |s| money(s.food_per_day)),
            ),
            Field::new(
                "Travel here by",
                "e.g. Flight (blank = no travel leg)",
                travel.map_or(String::new(), |t| t.mode.clone()),
            ),
            Field::new(
                "Travel time",
                "estimate, e.g. 13h 30m",
                travel.map_or(String::new(), |t| format_duration(t.duration_minutes)),
            ),
            Field::new(
                "Travel cost",
                "0",
                travel.map_or(String::new(), |t| money(t.cost)),
            ),
            Field::new("Departs (local)", "optional, default 10:00", depart),
        ],
    )
    .with_zone_lookup(STOP_PLACE, STOP_ZONE)
}

/// A valid IANA timezone from field `index`, or a form error.
fn parse_zone(form: &mut Form, index: usize) -> Option<String> {
    let zone = form.value(index).to_owned();
    if zone.is_empty() {
        form.fail(index, "Enter a time zone such as Europe/Paris, or UTC");
        return None;
    }
    if tz::get(&zone).is_none() {
        form.fail(
            index,
            format!("Unknown time zone \"{zone}\" (try e.g. Asia/Tokyo)"),
        );
        return None;
    }
    Some(zone)
}

fn parse_trip_form(form: &mut Form) -> Option<TripDetails> {
    let name = form.value(TRIP_NAME).to_owned();
    if name.is_empty() {
        form.fail(TRIP_NAME, "Give the trip a name");
        return None;
    }
    let Ok(start_date) = Date::parse(
        form.value(TRIP_START),
        format_description!("[year]-[month]-[day]"),
    ) else {
        form.fail(TRIP_START, "Start date must look like 2027-03-14");
        return None;
    };
    let currency = form.value(TRIP_CURRENCY).to_uppercase();
    if currency.is_empty() {
        form.fail(TRIP_CURRENCY, "Enter a currency, e.g. EUR");
        return None;
    }
    let home = form.value(TRIP_HOME).to_owned();
    let home_timezone = parse_zone(form, TRIP_HOME_ZONE)?;
    Some(TripDetails {
        name,
        start_date,
        currency,
        home,
        home_timezone,
    })
}

fn parse_stop_form(form: &mut Form, existing: Option<Stop>) -> Option<Stop> {
    let place = form.value(STOP_PLACE).to_owned();
    if place.is_empty() {
        form.fail(STOP_PLACE, "Enter a place");
        return None;
    }
    let timezone = parse_zone(form, STOP_ZONE)?;
    let nights = match form.value(STOP_NIGHTS).parse::<u32>() {
        Ok(n) if n <= MAX_NIGHTS => n,
        _ => {
            form.fail(
                STOP_NIGHTS,
                format!("Nights must be a whole number from 0 to {MAX_NIGHTS}"),
            );
            return None;
        }
    };
    let accommodation = parse_money(form, STOP_ACCOMMODATION, "Accommodation")?;
    let food = parse_money(form, STOP_FOOD, "Food")?;

    let mode = form.value(STOP_MODE).to_owned();
    let has_travel = [STOP_MODE, STOP_DURATION, STOP_TRAVEL_COST, STOP_DEPART]
        .iter()
        .any(|&i| !form.value(i).is_empty());
    let travel = if has_travel {
        let duration_minutes = match parse_duration(form.value(STOP_DURATION)) {
            Some(m) if m <= MAX_TRAVEL_MINUTES => m,
            Some(_) => {
                form.fail(STOP_DURATION, "Travel can be at most 30 days");
                return None;
            }
            None => {
                form.fail(
                    STOP_DURATION,
                    "Travel time must look like 13h 30m, 2:45 or 90m",
                );
                return None;
            }
        };
        let cost = parse_money(form, STOP_TRAVEL_COST, "Travel cost")?;
        let depart_local = if form.value(STOP_DEPART).is_empty() {
            None
        } else if let Some(t) = parse_time(form.value(STOP_DEPART)) {
            Some(t)
        } else {
            form.fail(
                STOP_DEPART,
                "Departure must be a local time like 21:45, or blank",
            );
            return None;
        };
        let mode = if mode.is_empty() {
            "Travel".to_owned()
        } else {
            mode
        };
        Some(Travel {
            mode,
            cost,
            duration_minutes,
            depart_local,
        })
    } else {
        None
    };

    let mut stop = existing.unwrap_or_else(|| Stop::new("", 0));
    stop.place = place;
    stop.timezone = timezone;
    stop.nights = nights;
    stop.accommodation_per_night = accommodation;
    stop.food_per_day = food;
    stop.travel = travel;
    Some(stop)
}

fn parse_money(form: &mut Form, index: usize, label: &str) -> Option<Decimal> {
    let text = form.value(index).replace(',', "");
    if text.is_empty() {
        return Some(Decimal::ZERO);
    }
    match Decimal::from_str(&text) {
        Ok(d) if d >= Decimal::ZERO => Some(d),
        _ => {
            form.fail(
                index,
                format!("{label} must be a positive amount like 120.50"),
            );
            None
        }
    }
}

fn parse_time(text: &str) -> Option<Time> {
    let (h, m) = text.split_once(':')?;
    Time::from_hms(h.trim().parse().ok()?, m.trim().parse().ok()?, 0).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal::dec;
    use time::macros::{date, time};

    fn app() -> (tempfile::TempDir, App) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        (dir, App::new(store, date!(2026 - 12 - 16)))
    }

    fn press(app: &mut App, code: KeyCode) {
        app.handle_key(KeyEvent::new(code, KeyModifiers::NONE));
    }

    fn type_text(app: &mut App, text: &str) {
        for c in text.chars() {
            press(app, KeyCode::Char(c));
        }
    }

    /// Clear the focused field and type a new value.
    fn set_field(app: &mut App, text: &str) {
        app.handle_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
        type_text(app, text);
    }

    fn view(app: &App) -> &TripView {
        match &app.screen {
            Screen::Trip(v) => v,
            Screen::Picker(_) => panic!("expected trip screen"),
        }
    }

    fn create_trip(app: &mut App, name: &str) {
        press(app, KeyCode::Char('n'));
        type_text(app, name);
        press(app, KeyCode::Tab);
        set_field(app, "2027-03-01");
        press(app, KeyCode::Tab);
        press(app, KeyCode::Tab);
        type_text(app, "Lisbon");
        press(app, KeyCode::Enter);
    }

    fn add_stop(app: &mut App, place: &str, zone: &str, nights: &str) {
        press(app, KeyCode::Char('a'));
        type_text(app, place);
        press(app, KeyCode::Tab);
        set_field(app, zone);
        press(app, KeyCode::Tab);
        set_field(app, nights);
        press(app, KeyCode::Enter);
    }

    #[test]
    fn creates_a_trip_with_stops_and_saves_it() {
        let (_dir, mut app) = app();
        create_trip(&mut app, "Big Loop");
        assert_eq!(
            view(&app).trip.home_timezone,
            "Europe/Lisbon",
            "home found from the city list"
        );
        add_stop(&mut app, "Lisbon", "Europe/Lisbon", "3");

        // A second stop reached by a long-haul flight. Its time zone comes
        // from the city lookup; departure is left to the default.
        press(&mut app, KeyCode::Char('a'));
        type_text(&mut app, "Tokyo");
        press(&mut app, KeyCode::Tab);
        press(&mut app, KeyCode::Tab);
        set_field(&mut app, "4");
        press(&mut app, KeyCode::Tab);
        type_text(&mut app, "120");
        press(&mut app, KeyCode::Tab);
        type_text(&mut app, "40.5");
        press(&mut app, KeyCode::Tab);
        type_text(&mut app, "Flight");
        press(&mut app, KeyCode::Tab);
        type_text(&mut app, "14h 30m");
        press(&mut app, KeyCode::Tab);
        type_text(&mut app, "1,050");
        press(&mut app, KeyCode::Enter);
        assert!(app.modal.is_none(), "form should have closed");

        let saved = app.store.load("big-loop").unwrap();
        assert_eq!(saved, view(&app).trip);
        assert_eq!(saved.start_date, date!(2027 - 03 - 01));
        let tokyo = &saved.stops[1];
        assert_eq!(
            (tokyo.place.as_str(), tokyo.timezone.as_str()),
            ("Tokyo", "Asia/Tokyo")
        );
        assert_eq!(tokyo.accommodation_per_night, dec!(120));
        assert_eq!(tokyo.food_per_day, dec!(40.5));
        let travel = tokyo.travel.as_ref().unwrap();
        assert_eq!(
            (travel.cost, travel.depart_local, travel.duration_minutes),
            (dec!(1050), None, 870)
        );
        // Leaves Lisbon 10:00 on 4 March, lands 09:30 in Tokyo on the 5th.
        let s = saved.schedule();
        assert_eq!(
            (s[1].arrive, s[1].transit_nights),
            (date!(2027 - 03 - 05), 1)
        );
        assert_eq!(saved.end_date(), date!(2027 - 03 - 09));
    }

    #[test]
    fn rejects_unknown_time_zones() {
        let (_dir, mut app) = app();
        create_trip(&mut app, "Trip");
        add_stop(&mut app, "Nowhere", "Mars/Olympus", "2");
        let Some(Modal::Stop { form, .. }) = &app.modal else {
            panic!("form closed")
        };
        assert_eq!(form.focus, STOP_ZONE);
        assert!(form.error.as_deref().unwrap().contains("Unknown time zone"));
    }

    #[test]
    fn departure_time_override_is_saved() {
        let (_dir, mut app) = app();
        create_trip(&mut app, "Trip");
        press(&mut app, KeyCode::Char('a'));
        type_text(&mut app, "Paris");
        for _ in 0..6 {
            press(&mut app, KeyCode::Tab);
        }
        type_text(&mut app, "2h");
        press(&mut app, KeyCode::Tab);
        press(&mut app, KeyCode::Tab);
        type_text(&mut app, "07:15");
        press(&mut app, KeyCode::Enter);
        let stop = &app.store.load("trip").unwrap().stops[0];
        assert_eq!(stop.timezone, "Europe/Paris");
        assert_eq!(
            stop.travel.as_ref().unwrap().depart_local,
            Some(time!(07:15))
        );
    }

    #[test]
    fn reorders_adjusts_nights_and_deletes_stops() {
        let (_dir, mut app) = app();
        create_trip(&mut app, "Trip");
        add_stop(&mut app, "A", "UTC", "2");
        add_stop(&mut app, "B", "UTC", "1");
        assert_eq!(view(&app).table.selected(), Some(1));

        press(&mut app, KeyCode::Char('K'));
        let places: Vec<_> = view(&app)
            .trip
            .stops
            .iter()
            .map(|s| s.place.clone())
            .collect();
        assert_eq!(places, ["B", "A"]);
        assert_eq!(view(&app).table.selected(), Some(0));

        press(&mut app, KeyCode::Char('+'));
        press(&mut app, KeyCode::Char('+'));
        assert_eq!(view(&app).trip.stops[0].nights, 3);
        press(&mut app, KeyCode::Char('-'));
        assert_eq!(app.store.load("trip").unwrap().stops[0].nights, 2);

        press(&mut app, KeyCode::Char('d'));
        press(&mut app, KeyCode::Char('y'));
        assert_eq!(app.store.load("trip").unwrap().stops.len(), 1);
        assert_eq!(view(&app).table.selected(), Some(0));
    }

    /// Open the new stop form and type a place, leaving the form open.
    fn start_stop(app: &mut App, place: &str) {
        press(app, KeyCode::Char('a'));
        type_text(app, place);
    }

    /// From the place field, move to accommodation and set both daily costs.
    fn set_costs(app: &mut App, accommodation: &str, food: &str) {
        for _ in 0..STOP_ACCOMMODATION {
            press(app, KeyCode::Tab);
        }
        set_field(app, accommodation);
        press(app, KeyCode::Tab);
        set_field(app, food);
    }

    fn form_costs(app: &App) -> (&str, &str) {
        let Some(Modal::Stop { form, .. }) = &app.modal else {
            panic!("form closed")
        };
        (form.value(STOP_ACCOMMODATION), form.value(STOP_FOOD))
    }

    fn stop_costs(app: &App) -> Vec<(Decimal, Decimal)> {
        let stops = &view(app).trip.stops;
        stops
            .iter()
            .map(|s| (s.accommodation_per_night, s.food_per_day))
            .collect()
    }

    #[test]
    fn daily_costs_are_reused_after_deleting_a_stop() {
        let (_dir, mut app) = app();
        create_trip(&mut app, "Trip");
        start_stop(&mut app, "Tokyo");
        set_costs(&mut app, "120", "40.5");
        press(&mut app, KeyCode::Enter);
        press(&mut app, KeyCode::Char('d'));
        press(&mut app, KeyCode::Char('y'));
        assert!(view(&app).trip.stops.is_empty());

        // The memory is saved with the trip.
        press(&mut app, KeyCode::Char('q'));
        press(&mut app, KeyCode::Enter);
        start_stop(&mut app, "tokyo");
        assert_eq!(form_costs(&app), ("120", "40.5"));
        press(&mut app, KeyCode::Enter);
        assert_eq!(stop_costs(&app), [(dec!(120), dec!(40.5))]);
    }

    #[test]
    fn reused_daily_costs_are_independent_copies() {
        let (_dir, mut app) = app();
        create_trip(&mut app, "Trip");
        start_stop(&mut app, "Tokyo");
        set_costs(&mut app, "120", "40");
        press(&mut app, KeyCode::Enter);
        start_stop(&mut app, "Tokyo");
        set_costs(&mut app, "200", "");
        press(&mut app, KeyCode::Enter);
        let expected = [(dec!(120), dec!(40)), (dec!(200), dec!(0))];
        assert_eq!(stop_costs(&app), expected);

        // Saving the first stop with its costs unchanged keeps the newer ones.
        press(&mut app, KeyCode::Char('k'));
        press(&mut app, KeyCode::Char('e'));
        press(&mut app, KeyCode::Enter);
        start_stop(&mut app, "Tokyo");
        assert_eq!(form_costs(&app), ("200", "40"));
    }

    #[test]
    fn suggested_costs_follow_the_place_but_not_over_typed_ones() {
        let (_dir, mut app) = app();
        create_trip(&mut app, "Trip");
        start_stop(&mut app, "Paris");
        set_costs(&mut app, "90", "30");
        press(&mut app, KeyCode::Enter);

        start_stop(&mut app, "Paris");
        assert_eq!(form_costs(&app), ("90", "30"));
        type_text(&mut app, " Nord");
        assert_eq!(form_costs(&app), ("", ""));
        set_costs(&mut app, "75", "");
        for _ in 0..STOP_FOOD {
            press(&mut app, KeyCode::BackTab);
        }
        set_field(&mut app, "Paris");
        assert_eq!(form_costs(&app), ("75", "30"));
    }

    #[test]
    fn costs_in_older_trip_files_are_remembered() {
        let (_dir, mut app) = app();
        let mut trip = Trip::new("Old", date!(2027 - 03 - 01), "EUR");
        let mut stop = Stop::new("Tokyo", 2);
        stop.timezone = "Asia/Tokyo".into();
        stop.food_per_day = dec!(40);
        trip.stops.push(stop);
        app.show_trip("old".into(), trip);
        press(&mut app, KeyCode::Char('d'));
        press(&mut app, KeyCode::Char('y'));
        start_stop(&mut app, "Tokyo");
        assert_eq!(form_costs(&app), ("", "40"));
    }

    #[test]
    fn invalid_input_keeps_the_form_open_with_an_error() {
        let (_dir, mut app) = app();
        create_trip(&mut app, "Trip");
        press(&mut app, KeyCode::Char('a'));
        type_text(&mut app, "Somewhere");
        press(&mut app, KeyCode::Tab);
        set_field(&mut app, "UTC");
        press(&mut app, KeyCode::Tab);
        set_field(&mut app, "lots");
        press(&mut app, KeyCode::Enter);
        let Some(Modal::Stop { form, .. }) = &app.modal else {
            panic!("form closed")
        };
        assert_eq!(form.focus, STOP_NIGHTS);
        assert!(form.error.as_deref().unwrap().contains("Nights"));
        assert!(view(&app).trip.stops.is_empty());
    }

    #[test]
    fn picker_lists_reopens_and_deletes_trips() {
        let (_dir, mut app) = app();
        create_trip(&mut app, "First");
        add_stop(&mut app, "A", "UTC", "2");
        press(&mut app, KeyCode::Char('q'));

        let Screen::Picker(picker) = &app.screen else {
            panic!("expected picker")
        };
        assert_eq!(picker.entries.len(), 1);
        assert_eq!(picker.list.selected(), Some(1));

        press(&mut app, KeyCode::Enter);
        assert_eq!(view(&app).trip.stops[0].place, "A");
        press(&mut app, KeyCode::Char('q'));
        press(&mut app, KeyCode::Char('d'));
        press(&mut app, KeyCode::Char('y'));
        let Screen::Picker(picker) = &app.screen else {
            panic!("expected picker")
        };
        assert!(picker.entries.is_empty());
    }

    #[test]
    fn exports_ics_into_the_store() {
        let (_dir, mut app) = app();
        create_trip(&mut app, "Trip");
        add_stop(&mut app, "A", "UTC", "2");
        press(&mut app, KeyCode::Char('x'));
        let path = app.store.export_path("trip");
        let ics = std::fs::read_to_string(path).unwrap();
        assert!(ics.contains("SUMMARY:A\r\n"));
        assert!(!app.status.as_ref().unwrap().error);
    }
}
