//! Geocodes locations with OpenStreetMap's Nominatim.
//!
//! Doctolib searches an area on the map. Each location is looked up once and
//! then cached in a file, as Nominatim's usage policy asks.

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::model::{Area, Location};
use crate::{Client, Country, Error, store, tr};

const PATH: &str = "/search";

/// Minimum distance from a location to the edge of the search area, about 5
/// km. Without it, searching for an address would find nothing nearby.
const MARGIN: f64 = 0.05;

/// Cached locations, keyed by what the user typed.
type Places = BTreeMap<String, Location>;

#[derive(Deserialize)]
struct Found {
    /// Empty for addresses.
    name: String,
    display_name: String,
    lat: String,
    lon: String,
    /// South, north, west, east.
    boundingbox: [String; 4],
}

impl Found {
    fn location(self) -> Result<Location, std::num::ParseFloatError> {
        let (latitude, longitude) = (self.lat.parse::<f64>()?, self.lon.parse::<f64>()?);
        let [south, north, west, east] = self.boundingbox;
        // Doctolib would search the whole country if the name were empty.
        let town = if self.name.is_empty() {
            self.display_name.clone()
        } else {
            self.name
        };
        Ok(Location {
            name: self.display_name,
            town,
            latitude,
            longitude,
            area: Area {
                south: south.parse::<f64>()?.min(latitude - MARGIN),
                north: north.parse::<f64>()?.max(latitude + MARGIN),
                west: west.parse::<f64>()?.min(longitude - MARGIN),
                east: east.parse::<f64>()?.max(longitude + MARGIN),
            },
        })
    }
}

/// Kilometers per degree of latitude.
const DEGREE: f64 = 111.2;

impl Location {
    /// Straight-line distance to a point in km, rounded to 100 m.
    pub(crate) fn distance(&self, latitude: f64, longitude: f64) -> f64 {
        let (from, to) = (self.latitude.to_radians(), latitude.to_radians());
        let east = (longitude - self.longitude).to_radians();
        let half = |angle: f64| (angle / 2.0).sin().powi(2);
        let angle = half(to - from) + from.cos() * to.cos() * half(east);
        let km = 2.0 * angle.sqrt().asin() * DEGREE.to_degrees();
        (km * 10.0).round() / 10.0
    }

    /// The area that covers everything within `radius` km.
    pub(crate) fn around(&self, radius: u32) -> Area {
        let north = f64::from(radius) / DEGREE;
        let east = north / self.latitude.to_radians().cos();
        Area {
            south: self.latitude - north,
            north: self.latitude + north,
            west: self.longitude - east,
            east: self.longitude + east,
        }
    }
}

impl Client {
    /// Finds the best match for a town, postal code or address.
    pub async fn location(&self, text: &str) -> Result<Location, Error> {
        let key = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if key.is_empty() {
            return Err(Error::InvalidInput(tr!(
                en: "the location is empty",
                de: "Der Ort ist leer",
                fr: "le lieu est vide",
                it: "il luogo è vuoto",
            )));
        }
        let text = key.to_lowercase();
        // Germany was supported first, so its keys have no country code.
        let key = match self.country {
            Country::Germany => text.clone(),
            country => format!("{}:{text}", country.code()),
        };
        if let Some(location) = self.stored_places(|places| places.get(&key).cloned()) {
            return Ok(location);
        }
        let query = [
            ("q", text.clone()),
            ("countrycodes", self.country.code().to_owned()),
            ("format", "jsonv2".to_owned()),
            ("limit", "1".to_owned()),
        ];
        let found: Vec<Found> = self.geocoder.get(PATH, &query).await?;
        let Some(found) = found.into_iter().next() else {
            return Err(Error::NotFound(tr!(
                en: "no location found for {text:?}",
                de: "kein Ort zu {text:?}",
                fr: "aucun lieu ne correspond à {text:?}",
                it: "nessun luogo corrisponde a {text:?}",
            )));
        };
        let location = found.location().map_err(|error| Error::UnexpectedAnswer {
            path: PATH.to_owned(),
            reason: error.to_string(),
        })?;
        self.stored_places(|places| places.insert(key, location.clone()));
        Ok(location)
    }

    /// Reads or updates the cache. If that fails, we just send another
    /// request.
    fn stored_places<T>(&self, change: impl FnOnce(&mut Places) -> Option<T>) -> Option<T> {
        let result = store::update(self.places.as_deref()?, change);
        result.unwrap_or_else(|error| {
            tracing::warn!(kind = %error.kind(), "can't use the location cache");
            None
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measures_distances() {
        let location = Location {
            name: "Musterstadt".to_owned(),
            town: "Musterstadt".to_owned(),
            latitude: 50.0,
            longitude: 8.0,
            area: Area {
                south: 0.0,
                north: 0.0,
                west: 0.0,
                east: 0.0,
            },
        };
        assert!(location.distance(50.0, 8.0).abs() < 0.01);
        // One degree north, then one degree east.
        assert!((location.distance(51.0, 8.0) - 111.2).abs() < 0.15);
        assert!((location.distance(50.0, 9.0) - 71.5).abs() < 0.15);
        let area = location.around(10);
        for (latitude, longitude) in [
            (area.north, 8.0),
            (area.south, 8.0),
            (50.0, area.west),
            (50.0, area.east),
        ] {
            assert!((location.distance(latitude, longitude) - 10.0).abs() < 0.15);
        }
    }
}
