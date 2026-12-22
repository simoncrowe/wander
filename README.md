# wander

A terminal app (TUI) for planning trips with several stops.

Add stops, set how many nights you stay at each, put them in order, and record
accommodation, food and travel costs. Give the trip a start date and wander
works out every other date and shows them in a calendar.

![A five-week Silk Road trip from Istanbul to Xi’an in wander, showing the list of stops, details for Kashgar and a colour-coded calendar](docs/screenshot.png)

![A four-week Trans-Siberian trip from Moscow to Vladivostok in wander, with nights on sleeper trains counted separately and shown in italics in the calendar](docs/screenshot-trans-siberian.png)

![A six-month Latin America trip from Mexico City to Valparaíso in wander, with month-long stays filling six months of the calendar](docs/screenshot-latin-america.png)

```
cargo run --release
```

## Keys

**Trip picker:** `↑`/`↓` select · `Enter` open · `n` new trip · `d` delete · `q` quit

**Trip screen:**

| Key | Action |
|---|---|
| `a` | add a stop after the selected one |
| `Enter` / `e` | edit the selected stop |
| `d` | delete the selected stop |
| `J` / `K` (or `Shift+↓`/`Shift+↑`) | move the stop down or up |
| `+` / `-` | add or remove a night |
| `t` | edit the trip's name, start date and currency |
| `[` / `]` | scroll the calendar by a month |
| `x` | export the trip as an `.ics` calendar file |
| `q` / `Esc` | back to the trip picker |

In forms: `Tab`/`↑`/`↓` move between fields, `Enter` saves, `Esc` cancels,
`Ctrl+U` clears the field.

## How dates are worked out

Nights are the thing you set. Only the trip's start date is stored. Every
other date is worked out from the nights at each stop and the travel between
them:

- Each stop has a **time zone**. Type a place and wander looks it up in a
  built-in list of about 34,000 cities. Use `Ctrl+N`/`Ctrl+P` to pick a
  different match (for example, Portland, Maine instead of Portland, Oregon),
  or type an IANA name such as `Asia/Tokyo` yourself. The trip has a home
  time zone too, which the first leg leaves from.
- **Travel** is an estimate: a mode, roughly how long it takes, and a cost. A
  leg leaves on the day you check out of the previous stop (for the first stop,
  the trip start date), at 10:00 local time unless you give a departure time.
- The **arrival** is worked out in the destination's time zone, and the stay
  starts on the local arrival date. If you arrive before 06:00 after
  travelling through the night, the stay starts the night before, because
  you'll need a bed for it.
- Nights spent travelling are counted separately and never take nights away
  from a stop. The table marks them as `+1n`, and the calendar shows travel
  days in italics. Crossing the date line eastwards can make you arrive on an
  earlier date than you left (marked `↺`).
- Food cost is the per-day amount multiplied by the number of nights.

## Remembered costs

Each trip remembers the accommodation and food costs you last entered for a
location (place and time zone), even if you delete the stop. When you add a
stop at the same location, the form fills them in for you to keep or change.
They are only copied: changing one stop's costs never affects another stop.

## Storage

There is one JSON file per trip in `~/.wander/`. Set `WANDER_HOME` to use a
different directory. Every change is saved straight away, writing to a temporary
file and then renaming it, so a crash can't leave a half-written file. Calendar
exports go to `~/.wander/exports/<trip>.ics`.

## Calendar export and timezones

- **Stays** are all-day events. All-day events in iCalendar have no timezone,
  so a stay from the 4th to the 7th shows on those dates wherever you view it.
- **Travel legs** are timed events in UTC. Calendar apps convert them to the
  viewer's local time, so the times are always correct. Each event's
  description also gives the local departure and arrival times.

## Data

The city list in `data/cities.tsv` comes from [GeoNames](https://www.geonames.org/)
(`cities15000`) and is licensed under
[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). To update it, run
`scripts/gen_cities.py` (see the instructions at the top of the script).

Time zone rules come from the system's time zone database, with a copy built
in as a fallback (via [jiff](https://github.com/BurntSushi/jiff)).
