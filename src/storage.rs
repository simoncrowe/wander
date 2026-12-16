//! Trip files under `~/.wander/` (or `$WANDER_HOME`), one JSON file per trip.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::model::{FORMAT_VERSION, Trip};

const EXTENSION: &str = "json";

pub struct Store {
    dir: PathBuf,
}

/// A trip file found in the store. Unreadable files are listed rather than
/// hidden, so the user can see that something is wrong.
pub struct TripEntry {
    pub id: String,
    pub trip: Result<Trip, String>,
}

impl Store {
    /// The store at `$WANDER_HOME`, or `~/.wander/` if that is unset.
    pub fn open_default() -> Result<Self> {
        let dir = match std::env::var_os("WANDER_HOME") {
            Some(dir) => PathBuf::from(dir),
            None => dirs::home_dir()
                .context("could not find your home directory")?
                .join(".wander"),
        };
        Self::open(dir)
    }

    pub fn open(dir: impl Into<PathBuf>) -> Result<Self> {
        let dir = dir.into();
        fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
        Ok(Store { dir })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.{EXTENSION}"))
    }

    /// All trips, most recently started first; unreadable files last.
    pub fn list(&self) -> Result<Vec<TripEntry>> {
        let mut entries = Vec::new();
        for item in
            fs::read_dir(&self.dir).with_context(|| format!("reading {}", self.dir.display()))?
        {
            let path = item?.path();
            if path.extension().and_then(|e| e.to_str()) != Some(EXTENSION) {
                continue;
            }
            let Some(id) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            if id.starts_with('.') {
                continue;
            }
            entries.push(TripEntry {
                id: id.to_owned(),
                trip: self.load(id).map_err(|e| format!("{e:#}")),
            });
        }
        entries.sort_by(|a, b| match (&a.trip, &b.trip) {
            (Ok(x), Ok(y)) => y
                .start_date
                .cmp(&x.start_date)
                .then_with(|| x.name.cmp(&y.name)),
            (Ok(_), Err(_)) => std::cmp::Ordering::Less,
            (Err(_), Ok(_)) => std::cmp::Ordering::Greater,
            (Err(_), Err(_)) => a.id.cmp(&b.id),
        });
        Ok(entries)
    }

    pub fn load(&self, id: &str) -> Result<Trip> {
        let path = self.path(id);
        let text =
            fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
        let trip: Trip =
            serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
        if trip.version > FORMAT_VERSION {
            bail!(
                "{} was written by a newer version of wander (format {}, this build reads up to {})",
                path.display(),
                trip.version,
                FORMAT_VERSION
            );
        }
        Ok(trip)
    }

    /// Write a trip atomically: a crash mid-save leaves the old file intact.
    pub fn save(&self, id: &str, trip: &Trip) -> Result<()> {
        let path = self.path(id);
        let tmp = self.dir.join(format!(".{id}.{EXTENSION}.tmp"));
        let json = serde_json::to_string_pretty(trip)?;
        let mut file =
            fs::File::create(&tmp).with_context(|| format!("writing {}", tmp.display()))?;
        file.write_all(json.as_bytes())?;
        file.write_all(b"\n")?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, &path).with_context(|| format!("saving {}", path.display()))?;
        Ok(())
    }

    pub fn delete(&self, id: &str) -> Result<()> {
        let path = self.path(id);
        fs::remove_file(&path).with_context(|| format!("deleting {}", path.display()))
    }

    /// A new, unused file id derived from the trip name.
    pub fn new_id(&self, name: &str) -> String {
        let base = slugify(name);
        let base = if base.is_empty() {
            "trip".to_owned()
        } else {
            base
        };
        let mut id = base.clone();
        let mut n = 2;
        while self.path(&id).exists() {
            id = format!("{base}-{n}");
            n += 1;
        }
        id
    }

    /// Where a trip's calendar export is written.
    pub fn export_path(&self, id: &str) -> PathBuf {
        self.dir.join("exports").join(format!("{id}.ics"))
    }

    pub fn write_export(&self, id: &str, contents: &str) -> Result<PathBuf> {
        let path = self.export_path(id);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
        }
        fs::write(&path, contents).with_context(|| format!("writing {}", path.display()))?;
        Ok(path)
    }
}

fn slugify(name: &str) -> String {
    let mut slug = String::new();
    for c in name.chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            slug.push(c);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    slug.trim_end_matches('-').chars().take(60).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Stop;
    use time::macros::date;

    fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("wander")).unwrap();
        (dir, store)
    }

    #[test]
    fn round_trips_a_trip() {
        let (_dir, store) = store();
        let mut trip = Trip::new("Asia loop", date!(2026 - 05 - 01), "EUR");
        trip.stops.push(Stop::new("Tokyo", 4));
        store.save("asia-loop", &trip).unwrap();
        assert_eq!(store.load("asia-loop").unwrap(), trip);
        assert!(!store.dir().join(".asia-loop.json.tmp").exists());
    }

    #[test]
    fn lists_trips_and_reports_broken_files() {
        let (_dir, store) = store();
        store
            .save("a", &Trip::new("Old", date!(2025 - 01 - 01), "EUR"))
            .unwrap();
        store
            .save("b", &Trip::new("New", date!(2027 - 01 - 01), "EUR"))
            .unwrap();
        fs::write(store.dir().join("broken.json"), "{").unwrap();
        fs::write(store.dir().join("notes.txt"), "ignored").unwrap();

        let entries = store.list().unwrap();
        let ids: Vec<_> = entries.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["b", "a", "broken"]);
        assert!(entries[2].trip.is_err());
    }

    #[test]
    fn refuses_newer_format_versions() {
        let (_dir, store) = store();
        let mut trip = Trip::new("Future", date!(2026 - 01 - 01), "EUR");
        trip.version = FORMAT_VERSION + 1;
        store.save("future", &trip).unwrap();
        let err = store.load("future").unwrap_err();
        assert!(format!("{err:#}").contains("newer version"));
    }

    #[test]
    fn new_ids_are_slugs_and_unique() {
        let (_dir, store) = store();
        assert_eq!(
            store.new_id("Round the World, 2027!"),
            "round-the-world-2027"
        );
        assert_eq!(store.new_id("!!!"), "trip");
        store
            .save("japan", &Trip::new("Japan", date!(2026 - 01 - 01), "JPY"))
            .unwrap();
        assert_eq!(store.new_id("Japan"), "japan-2");
    }

    #[test]
    fn deletes_trips() {
        let (_dir, store) = store();
        store
            .save("x", &Trip::new("X", date!(2026 - 01 - 01), "EUR"))
            .unwrap();
        store.delete("x").unwrap();
        assert!(store.list().unwrap().is_empty());
    }
}
