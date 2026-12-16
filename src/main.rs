//! wander: plan multi-hop trips in the terminal.

mod app;
mod cities;
mod form;
mod ics;
mod model;
mod storage;
mod tz;
mod ui;

use anyhow::Result;
use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{self, Event};
use time::OffsetDateTime;

use crate::app::App;
use crate::storage::Store;

fn main() -> Result<()> {
    let store = Store::open_default()?;
    let today = OffsetDateTime::now_local()
        .unwrap_or_else(|_| OffsetDateTime::now_utc())
        .date();
    let mut app = App::new(store, today);
    ratatui::run(|terminal| run(terminal, &mut app))
}

fn run(terminal: &mut DefaultTerminal, app: &mut App) -> Result<()> {
    while !app.quit {
        terminal.draw(|frame| ui::draw(frame, app))?;
        if let Event::Key(key) = event::read()? {
            app.handle_key(key);
        }
    }
    Ok(())
}
