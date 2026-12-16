//! Built-in lookup of populated places and their IANA timezones.
//!
//! The data is GeoNames' `cities15000` list (places with more than 15,000
//! people), trimmed by `scripts/gen_cities.py`. GeoNames data is licensed
//! under CC BY 4.0: <https://www.geonames.org/>.

use std::sync::OnceLock;

static DATA: &str = include_str!("../data/cities.tsv");

#[derive(Debug)]
pub struct City {
    pub name: &'static str,
    pub region: &'static str,
    pub country: &'static str,
    pub timezone: &'static str,
    /// Lowercased name, and lowercased accent-free name, for searching.
    keys: (String, String),
}

impl City {
    /// e.g. "Portland, Oregon, United States". The region is left out when it
    /// just repeats the name ("Kyoto, Japan").
    pub fn label(&self) -> String {
        if self.region.is_empty() || self.region == self.name {
            format!("{}, {}", self.name, self.country)
        } else {
            format!("{}, {}, {}", self.name, self.region, self.country)
        }
    }
}

fn all() -> &'static [City] {
    static CITIES: OnceLock<Vec<City>> = OnceLock::new();
    CITIES.get_or_init(|| {
        DATA.lines()
            .filter(|line| !line.starts_with('#'))
            .filter_map(|line| {
                let mut cols = line.split('\t');
                let name = cols.next()?;
                let ascii = cols.next()?;
                let region = cols.next()?;
                let country = cols.next()?;
                let _population = cols.next()?;
                let timezone = cols.next()?;
                let ascii = if ascii.is_empty() { name } else { ascii };
                Some(City {
                    name,
                    region,
                    country,
                    timezone,
                    keys: (name.to_lowercase(), ascii.to_lowercase()),
                })
            })
            .collect()
    })
}

/// Places whose name starts with `query`, most populous first, with exact
/// name matches ahead of the rest. Text after a comma narrows by region or
/// country: "portland, maine".
pub fn search(query: &str, limit: usize) -> Vec<&'static City> {
    let query = query.trim().to_lowercase();
    let (name, qualifier) = match query.split_once(',') {
        Some((name, rest)) => (name.trim(), rest.trim()),
        None => (query.as_str(), ""),
    };
    if name.is_empty() {
        return Vec::new();
    }
    let qualifies = |city: &City| {
        qualifier.is_empty()
            || city.region.to_lowercase().starts_with(qualifier)
            || city.country.to_lowercase().starts_with(qualifier)
    };
    let (mut exact, mut prefix) = (Vec::new(), Vec::new());
    for city in all() {
        let (key, ascii) = (&city.keys.0, &city.keys.1);
        let bucket = if key == name || ascii == name {
            &mut exact
        } else if key.starts_with(name) || ascii.starts_with(name) {
            &mut prefix
        } else {
            continue;
        };
        if qualifies(city) {
            bucket.push(city);
        }
        if exact.len() >= limit {
            break;
        }
    }
    exact.extend(prefix);
    exact.truncate(limit);
    exact
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zones(query: &str) -> Vec<&'static str> {
        search(query, 5).iter().map(|c| c.timezone).collect()
    }

    #[test]
    fn finds_cities_by_prefix_and_population() {
        assert_eq!(search("kyoto", 1)[0].timezone, "Asia/Tokyo");
        assert_eq!(search("Kyoto", 1)[0].label(), "Kyoto, Japan");
        // Exact matches come before longer names that share the prefix.
        assert_eq!(search("paris", 1)[0].country, "France");
        assert!(search("xyzzyplugh", 5).is_empty());
        assert!(search("  ", 5).is_empty());
    }

    #[test]
    fn ignores_accents_and_case() {
        assert_eq!(zones("zurich")[0], "Europe/Zurich");
        assert_eq!(zones("ZÜRICH")[0], "Europe/Zurich");
        assert_eq!(zones("sao paulo")[0], "America/Sao_Paulo");
    }

    #[test]
    fn narrows_by_region_or_country() {
        assert_eq!(zones("portland")[0], "America/Los_Angeles");
        assert_eq!(zones("portland, maine")[0], "America/New_York");
        assert_eq!(
            search("Portland, Maine", 1)[0].label(),
            "Portland, Maine, United States"
        );
        assert_eq!(search("perth, united k", 1)[0].timezone, "Europe/London");
    }
}
