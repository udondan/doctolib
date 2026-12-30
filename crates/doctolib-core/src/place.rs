//! Finds places with Nominatim of OpenStreetMap.
//!
//! Doctolib searches an area on the map. Places are looked up once and then
//! read from a file, as the usage policy of Nominatim asks.

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::model::{Area, Place};
use crate::{Client, Country, Error, store};

const PATH: &str = "/search";

/// The least extent of the searched area to each side of the place, about
/// 5 km: an address has practices around it, not in it.
const MARGIN: f64 = 0.05;

/// The places by what the user typed.
type Places = BTreeMap<String, Place>;

#[derive(Deserialize)]
struct Found {
    /// Empty for an address.
    name: String,
    display_name: String,
    lat: String,
    lon: String,
    /// South, north, west, east.
    boundingbox: [String; 4],
}

impl Found {
    fn place(self) -> Result<Place, std::num::ParseFloatError> {
        let (latitude, longitude) = (self.lat.parse::<f64>()?, self.lon.parse::<f64>()?);
        let [south, north, west, east] = self.boundingbox;
        // Without a name, Doctolib searches the whole country.
        let town = if self.name.is_empty() {
            self.display_name.clone()
        } else {
            self.name
        };
        Ok(Place {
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

/// The length of a degree of latitude in km.
const DEGREE: f64 = 111.2;

impl Place {
    /// How far a point is from the place in km, as the crow flies, rounded to
    /// 100 m.
    pub(crate) fn distance(&self, latitude: f64, longitude: f64) -> f64 {
        let (from, to) = (self.latitude.to_radians(), latitude.to_radians());
        let east = (longitude - self.longitude).to_radians();
        let half = |angle: f64| (angle / 2.0).sin().powi(2);
        let angle = half(to - from) + from.cos() * to.cos() * half(east);
        let km = 2.0 * angle.sqrt().asin() * DEGREE.to_degrees();
        (km * 10.0).round() / 10.0
    }

    /// The area with everything within `radius` km.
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
    /// The place that fits `text` best: a town, a postal code or an address.
    pub async fn place(&self, text: &str) -> Result<Place, Error> {
        let key = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if key.is_empty() {
            return Err(Error::InvalidInput("the place is empty".to_owned()));
        }
        let text = key.to_lowercase();
        // The places of Germany came first and have no code.
        let key = match self.country {
            Country::Germany => text.clone(),
            country => format!("{}:{text}", country.code()),
        };
        if let Some(place) = self.stored_places(|places| places.get(&key).cloned()) {
            return Ok(place);
        }
        let query = [
            ("q", text.clone()),
            ("countrycodes", self.country.code().to_owned()),
            ("format", "jsonv2".to_owned()),
            ("limit", "1".to_owned()),
        ];
        let found: Vec<Found> = self.geocoder.get(PATH, &query).await?;
        let Some(found) = found.into_iter().next() else {
            return Err(Error::NotFound(format!("no place fits {text:?}")));
        };
        let place = found.place().map_err(|error| Error::UnexpectedAnswer {
            path: PATH.to_owned(),
            reason: error.to_string(),
        })?;
        self.stored_places(|places| places.insert(key, place.clone()));
        Ok(place)
    }

    /// Reads or changes the stored places. A failure only costs a request.
    fn stored_places<T>(&self, change: impl FnOnce(&mut Places) -> Option<T>) -> Option<T> {
        let result = store::update(self.places.as_deref()?, change);
        result.unwrap_or_else(|error| {
            tracing::warn!(kind = %error.kind(), "cannot use the stored places");
            None
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measures_distances() {
        let place = Place {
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
        assert!(place.distance(50.0, 8.0).abs() < 0.01);
        // A degree to the north, and one to the east.
        assert!((place.distance(51.0, 8.0) - 111.2).abs() < 0.15);
        assert!((place.distance(50.0, 9.0) - 71.5).abs() < 0.15);
        let area = place.around(10);
        for (latitude, longitude) in [
            (area.north, 8.0),
            (area.south, 8.0),
            (50.0, area.west),
            (50.0, area.east),
        ] {
            assert!((place.distance(latitude, longitude) - 10.0).abs() < 0.15);
        }
    }
}
