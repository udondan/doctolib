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
