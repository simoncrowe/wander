//! Rendering. Everything shown is derived from `App` on each frame.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::calendar::{CalendarEventStore, Monthly};
use ratatui::widgets::{
    Block, BorderType, Cell, Clear, List, ListItem, Paragraph, Row, Table, Wrap,
};
use rust_decimal::Decimal;
use time::macros::format_description;
use time::{Date, Month};

use crate::app::{App, Modal, Picker, Screen, TripView};
use crate::form::centered;
use crate::model::{self, StopSchedule, Trip, format_duration};
use crate::tz;

/// Per-stop colours, used in the table swatch and the calendar.
const PALETTE: [Color; 8] = [
    Color::Rgb(122, 162, 247),
    Color::Rgb(158, 206, 106),
    Color::Rgb(224, 175, 104),
    Color::Rgb(187, 154, 247),
    Color::Rgb(125, 207, 255),
    Color::Rgb(247, 118, 142),
    Color::Rgb(255, 158, 100),
    Color::Rgb(115, 218, 202),
];

const ACCENT: Color = Color::Cyan;
const MUTED: Color = Color::DarkGray;

fn stop_color(i: usize) -> Color {
    PALETTE[i % PALETTE.len()]
}

fn money(d: Decimal) -> String {
    format!("{:.2}", d.round_dp(2))
}

fn short_date(d: Date) -> String {
    d.format(format_description!(
        "[weekday repr:short] [day] [month repr:short]"
    ))
    .unwrap_or_default()
}

fn long_date(d: Date) -> String {
    d.format(format_description!(
        "[weekday repr:short] [day] [month repr:short] [year]"
    ))
    .unwrap_or_default()
}

fn panel(title: &str) -> Block<'_> {
    Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(MUTED))
        .title(Line::from(format!(" {title} ")).fg(ACCENT).bold())
}

pub fn draw(frame: &mut Frame, app: &mut App) {
    let [main, status_area, help_area] = Layout::vertical([
        Constraint::Fill(1),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .areas(frame.area());

    let help = match &mut app.screen {
        Screen::Picker(picker) => {
            draw_picker(frame, main, picker, &app.store.dir().display().to_string());
            "↑↓ select · ⏎ open · n new trip · d delete · q quit"
        }
        Screen::Trip(view) => {
            draw_trip(frame, main, view, app.today);
            "a add · ⏎/e edit · d delete · J/K move · +/- nights · t trip · [ ] months · x export .ics · q back"
        }
    };

    if let Some(status) = &app.status {
        let color = if status.error {
            Color::Red
        } else {
            Color::Green
        };
        frame.render_widget(
            Line::from(format!(" {}", status.message)).fg(color),
            status_area,
        );
    }
    frame.render_widget(Line::from(format!(" {help}")).fg(MUTED), help_area);

    match &app.modal {
        Some(Modal::NewTrip(form) | Modal::EditTrip(form) | Modal::Stop { form, .. }) => {
            form.render(frame, frame.area());
        }
        Some(Modal::Confirm { message, .. }) => draw_confirm(frame, message),
        None => {}
    }
}

fn draw_picker(frame: &mut Frame, area: Rect, picker: &mut Picker, dir: &str) {
    let area = centered(area, 90, (picker.entries.len() as u16 + 6).max(10));
    let mut items = vec![ListItem::new(Line::from("+ New trip").fg(ACCENT).bold())];
    for entry in &picker.entries {
        let line = match &entry.trip {
            Ok(trip) => {
                let stops = trip.stops.len();
                Line::from(vec![
                    Span::raw(trip.name.clone()).bold(),
                    Span::raw(format!(
                        "  {} → {} · {} stop{} · {} nights · {} {}",
                        long_date(trip.start_date),
                        long_date(trip.end_date()),
                        stops,
                        if stops == 1 { "" } else { "s" },
                        trip.total_nights(),
                        money(trip.costs().total()),
                        trip.currency,
                    ))
                    .fg(MUTED),
                ])
            }
            Err(e) => Line::from(format!("{} (unreadable: {e})", entry.id)).fg(Color::Red),
        };
        items.push(ListItem::new(line));
    }
    let list = List::new(items)
        .block(
            panel("wander · your trips")
                .title_bottom(Line::from(format!(" {dir} ")).fg(MUTED).right_aligned()),
        )
        .highlight_symbol("▶ ")
        .highlight_style(Style::new().bg(Color::Rgb(40, 44, 52)));
    frame.render_stateful_widget(list, area, &mut picker.list);
}

fn draw_trip(frame: &mut Frame, area: Rect, view: &mut TripView, today: Date) {
    let schedule = view.trip.schedule();
    let selected = view.table.selected().filter(|&i| i < view.trip.stops.len());

    let [header, body, calendar] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Fill(1),
        Constraint::Length(10),
    ])
    .areas(area);

    draw_header(frame, header, &view.trip);

    let [table_area, details_area] =
        Layout::horizontal([Constraint::Fill(1), Constraint::Length(42)]).areas(body);
    draw_stops(frame, table_area, view, &schedule);
    draw_details(frame, details_area, &view.trip, &schedule, selected);
    draw_calendar(frame, calendar, view, &schedule, selected, today);
}

fn draw_header(frame: &mut Frame, area: Rect, trip: &Trip) {
    let costs = trip.costs();
    let line = Line::from(vec![
        Span::raw(format!(" {} ", trip.name))
            .fg(Color::Black)
            .bg(ACCENT)
            .bold(),
        Span::raw(format!(
            "  {} → {}  ·  {} nights{}  ·  ",
            long_date(trip.start_date),
            long_date(trip.end_date()),
            trip.total_nights(),
            match trip.transit_nights() {
                0 => String::new(),
                n => format!(" + {n} travelling"),
            }
        )),
        Span::raw(format!("{} {}", money(costs.total()), trip.currency)).bold(),
        Span::raw(format!(
            "  (stay {} · food {} · travel {})",
            money(costs.accommodation),
            money(costs.food),
            money(costs.travel)
        ))
        .fg(MUTED),
    ]);
    frame.render_widget(line, area);
}

fn draw_stops(frame: &mut Frame, area: Rect, view: &mut TripView, schedule: &[StopSchedule]) {
    let block = panel("Stops");
    if view.trip.stops.is_empty() {
        let text = Text::from(vec![
            Line::raw(""),
            Line::from("No stops yet. Press a to add one.").fg(MUTED),
        ])
        .centered();
        frame.render_widget(Paragraph::new(text).block(block), area);
        return;
    }

    let rows = view
        .trip
        .stops
        .iter()
        .zip(schedule)
        .enumerate()
        .map(|(i, (stop, sched))| {
            let travel = stop.travel.as_ref().map_or(String::new(), |t| {
                let mut text = format!("{} ~{}", t.mode, format_duration(t.duration_minutes));
                match sched.transit_nights {
                    0 => {}
                    n if n < 0 => text.push_str(" ↺"),
                    n => text.push_str(&format!(" +{n}n")),
                }
                text
            });
            Row::new(vec![
                Cell::from(Span::raw("█").fg(stop_color(i))),
                Cell::from(format!("{}", i + 1)),
                Cell::from(stop.place.clone()),
                Cell::from(short_date(sched.arrive)),
                Cell::from(short_date(sched.depart)),
                Cell::from(Line::from(stop.nights.to_string()).right_aligned()),
                Cell::from(travel).fg(MUTED),
                Cell::from(Line::from(money(stop.costs().total())).right_aligned()),
            ])
        });
    let header = Row::new([
        "",
        "#",
        "Place",
        "Arrive",
        "Leave",
        "Nights",
        "Travel here",
        "Cost",
    ])
    .style(Style::new().fg(ACCENT).bold());
    let table = Table::new(
        rows,
        [
            Constraint::Length(1),
            Constraint::Length(3),
            Constraint::Fill(1),
            Constraint::Length(10),
            Constraint::Length(10),
            Constraint::Length(6),
            Constraint::Length(22),
            Constraint::Length(11),
        ],
    )
    .header(header)
    .block(block)
    .row_highlight_style(
        Style::new()
            .bg(Color::Rgb(40, 44, 52))
            .add_modifier(Modifier::BOLD),
    )
    .highlight_symbol("▶ ");
    frame.render_stateful_widget(table, area, &mut view.table);
}

fn draw_details(
    frame: &mut Frame,
    area: Rect,
    trip: &Trip,
    schedule: &[StopSchedule],
    selected: Option<usize>,
) {
    let block = panel("Details");
    let Some(i) = selected else {
        frame.render_widget(block, area);
        return;
    };
    let (stop, sched) = (&trip.stops[i], &schedule[i]);
    let costs = stop.costs();
    let cur = &trip.currency;
    let label = |s: &str| Span::raw(format!("{s:<14}")).fg(MUTED);

    let mut lines = vec![
        Line::from(Span::raw(stop.place.clone()).fg(stop_color(i)).bold()),
        Line::raw(""),
        Line::from(vec![label("Arrive"), Span::raw(long_date(sched.arrive))]),
        Line::from(vec![label("Leave"), Span::raw(long_date(sched.depart))]),
        Line::from(vec![label("Nights"), Span::raw(stop.nights.to_string())]),
        Line::raw(""),
    ];
    lines.insert(
        5,
        Line::from(vec![label("Time zone"), Span::raw(stop.timezone.clone())]),
    );
    match (&stop.travel, &sched.travel) {
        (Some(t), Some(leg)) => {
            let fmt = "%a %d %b %H:%M %Z";
            let transit = match sched.transit_nights {
                0 => Span::raw("none"),
                1 => Span::raw("1 night"),
                n if n > 1 => Span::raw(format!("{n} nights")),
                _ => Span::raw("date line: a day lived twice").fg(Color::Yellow),
            };
            lines.extend([
                Line::from(vec![
                    label("Travel"),
                    Span::raw(format!("{} from {}", t.mode, trip.origin(i))),
                ]),
                Line::from(vec![
                    label("  departs"),
                    Span::raw(leg.depart.strftime(fmt).to_string()),
                    Span::raw(if t.depart_local.is_some() { "" } else { " *" }).fg(MUTED),
                ]),
                Line::from(vec![
                    label("  arrives"),
                    Span::raw(leg.arrive.strftime(fmt).to_string()),
                ]),
                Line::from(vec![
                    label("  takes"),
                    Span::raw(format!("~{}", format_duration(t.duration_minutes))),
                ]),
                Line::from(vec![label("  overnight"), transit]),
            ]);
            if t.depart_local.is_none() {
                lines.push(Line::from("  * default departure time").fg(MUTED));
            }
        }
        _ => lines.push(Line::from(vec![
            label("Travel"),
            Span::raw("none").fg(MUTED),
        ])),
    }
    lines.extend([
        Line::raw(""),
        Line::from(vec![
            label("Stay"),
            Span::raw(format!("{} {cur}", money(costs.accommodation))),
            Span::raw(format!("  ({}/night)", money(stop.accommodation_per_night))).fg(MUTED),
        ]),
        Line::from(vec![
            label("Food"),
            Span::raw(format!("{} {cur}", money(costs.food))),
            Span::raw(format!("  ({}/day)", money(stop.food_per_day))).fg(MUTED),
        ]),
        Line::from(vec![
            label("Travel"),
            Span::raw(format!("{} {cur}", money(costs.travel))),
        ]),
        Line::from(vec![
            label("Total"),
            Span::raw(format!("{} {cur}", money(costs.total()))).bold(),
        ]),
    ]);
    frame.render_widget(
        Paragraph::new(lines)
            .block(block)
            .wrap(Wrap { trim: false }),
        area,
    );
}

fn draw_calendar(
    frame: &mut Frame,
    area: Rect,
    view: &TripView,
    schedule: &[StopSchedule],
    selected: Option<usize>,
    today: Date,
) {
    let block = panel("Calendar");
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let mut events = CalendarEventStore::default();
    events.add(
        today,
        Style::new().fg(ACCENT).add_modifier(Modifier::REVERSED),
    );
    for (i, sched) in schedule.iter().enumerate() {
        let emphasis = if Some(i) == selected {
            Modifier::BOLD | Modifier::UNDERLINED
        } else {
            Modifier::empty()
        };
        // Days spent in transit (overnight legs): coloured text, no fill.
        if let Some(leg) = &sched.travel {
            let first = tz::from_civil_date(leg.depart.date());
            let last = tz::from_civil_date(leg.arrive.date()).and_then(|d| d.next_day());
            if let (Some(first), Some(last)) = (first, last) {
                for day in model::dates(first, last) {
                    events.add(
                        day,
                        Style::new()
                            .fg(stop_color(i))
                            .add_modifier(Modifier::ITALIC | emphasis),
                    );
                }
            }
        }
        for night in sched.nights() {
            events.add(
                night,
                Style::new()
                    .fg(Color::Black)
                    .bg(stop_color(i))
                    .add_modifier(emphasis),
            );
        }
    }

    // Start at the selected stop's month (or the trip start), shifted by [ / ].
    let anchor = selected.map_or(view.trip.start_date, |i| schedule[i].arrive);
    let first = add_months(anchor, view.month_offset);

    const MONTH_WIDTH: u16 = 21;
    const GAP: u16 = 2;
    let fits = ((inner.width + GAP) / (MONTH_WIDTH + GAP)).max(1);
    // Don't pad with months after the trip has ended.
    let end = view.trip.end_date();
    let span = (end.year() - first.year()) * 12 + i32::from(u8::from(end.month()))
        - i32::from(u8::from(first.month()))
        + 1;
    let count = fits.min(span.clamp(1, i32::from(u16::MAX)) as u16);
    let areas = Layout::horizontal(std::iter::repeat_n(
        Constraint::Length(MONTH_WIDTH),
        count as usize,
    ))
    .spacing(GAP)
    .split(inner);

    for (n, month_area) in areas.iter().enumerate() {
        let month = add_months(first, n as i32);
        let calendar = Monthly::new(month, &events)
            .show_month_header(Style::new().bold())
            .show_weekdays_header(Style::new().fg(MUTED))
            .default_style(Style::new());
        frame.render_widget(calendar, *month_area);
    }
}

/// The first day of the month `months` after the one containing `date`.
fn add_months(date: Date, months: i32) -> Date {
    let index = date.year() * 12 + i32::from(u8::from(date.month())) - 1 + months;
    let (year, month) = (index.div_euclid(12), index.rem_euclid(12) as u8 + 1);
    Month::try_from(month)
        .ok()
        .and_then(|m| Date::from_calendar_date(year, m, 1).ok())
        .unwrap_or(date)
}

fn draw_confirm(frame: &mut Frame, message: &str) {
    let area = centered(frame.area(), (message.len() as u16 + 6).max(30), 5);
    frame.render_widget(Clear, area);
    let text = Text::from(vec![
        Line::from(message),
        Line::raw(""),
        Line::from("y: yes · n: no").fg(MUTED),
    ]);
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(Color::Red));
    frame.render_widget(Paragraph::new(text).block(block).centered(), area);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::Store;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use time::macros::date;

    #[test]
    fn add_months_wraps_years() {
        assert_eq!(add_months(date!(2026 - 12 - 16), 1), date!(2027 - 01 - 01));
        assert_eq!(add_months(date!(2026 - 01 - 31), -1), date!(2025 - 12 - 01));
        assert_eq!(add_months(date!(2026 - 05 - 09), 0), date!(2026 - 05 - 01));
    }

    fn render(app: &mut App) -> String {
        let mut terminal = Terminal::new(TestBackend::new(140, 36)).unwrap();
        terminal.draw(|f| draw(f, app)).unwrap();
        let buffer = terminal.backend().buffer();
        (0..buffer.area.height)
            .map(|y| {
                (0..buffer.area.width)
                    .map(|x| buffer[(x, y)].symbol())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn renders_picker_and_trip_screens() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let mut trip = Trip::new("Southeast Asia", date!(2027 - 01 - 10), "USD");
        trip.stops.push(crate::model::Stop::new("Bangkok", 4));
        trip.stops.push(crate::model::Stop::new("Hanoi", 3));
        store.save("sea", &trip).unwrap();

        let mut app = App::new(store, date!(2026 - 12 - 16));
        let picker = render(&mut app);
        assert!(picker.contains("+ New trip"), "{picker}");
        assert!(picker.contains("Southeast Asia"), "{picker}");

        use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        let screen = render(&mut app);
        assert!(
            screen.contains("Bangkok") && screen.contains("Hanoi"),
            "{screen}"
        );
        assert!(screen.contains("January 2027"), "{screen}");
        assert!(
            screen.contains("Sun 10 Jan 2027 → Sun 17 Jan 2027"),
            "{screen}"
        );
    }
}
