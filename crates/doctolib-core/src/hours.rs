//! When the user has time: hours of the day and days of the week.

use jiff::civil::{Date, DateTime, Time};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize, Serializer};

use crate::Error;

/// A day of the week.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Weekday {
    Mon,
    Tue,
    Wed,
    Thu,
    Fri,
    Sat,
    Sun,
}

impl Weekday {
    pub(crate) const ALL: [Self; 7] = [
        Self::Mon,
        Self::Tue,
        Self::Wed,
        Self::Thu,
        Self::Fri,
        Self::Sat,
        Self::Sun,
    ];
    /// The names, English and German, in the order of [`Self::ALL`].
    const NAMES: [[&str; 2]; 7] = [
        ["monday", "montag"],
        ["tuesday", "dienstag"],
        ["wednesday", "mittwoch"],
        ["thursday", "donnerstag"],
        ["friday", "freitag"],
        ["saturday", "samstag"],
        ["sunday", "sonntag"],
    ];

    /// The day with this name, or the start of it, like `fri`, `fr` or
    /// `Freitag`.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim().to_lowercase();
        let starts = |names: &[&str; 2]| names.iter().any(|name| name.starts_with(&text));
        let at = Self::NAMES.iter().position(starts);
        at.filter(|_| text.len() >= 2).map(|at| Self::ALL[at])
    }

    pub fn name(self) -> &'static str {
        &Self::NAMES[self as usize][0][..3]
    }

    fn of(day: Date) -> Self {
        let at = day.weekday().to_monday_zero_offset();
        Self::ALL[usize::try_from(at).unwrap_or_default()]
    }
}

/// Which appointments fit, by their start in the local time of the practice.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Hours {
    /// Not earlier than this, like `17:00`.
    #[serde(serialize_with = "minute")]
    #[schemars(with = "Option<String>")]
    pub after: Option<Time>,
    /// Earlier than this.
    #[serde(serialize_with = "minute")]
    #[schemars(with = "Option<String>")]
    pub before: Option<Time>,
    /// On one of these days. Empty for any day.
    pub weekdays: Vec<Weekday>,
}

#[expect(clippy::ref_option, reason = "serde wants it")]
fn minute<S: Serializer>(time: &Option<Time>, to: S) -> Result<S::Ok, S::Error> {
    let text = time.map(|time| time.strftime("%H:%M").to_string());
    text.serialize(to)
}

impl Hours {
    /// Whether every appointment fits.
    pub fn any(&self) -> bool {
        *self == Self::default()
    }

    /// Refuses hours that no appointment fits.
    pub(crate) fn check(&self) -> Result<(), Error> {
        let empty = |(after, before)| after >= before;
        if self.after.zip(self.before).is_some_and(empty) {
            let message =
                "the time after which appointments fit must be earlier than the one before";
            return Err(Error::InvalidInput(message.to_owned()));
        }
        Ok(())
    }

    /// Whether an appointment fits that starts then, like
    /// `2027-01-21T17:30:00.000+01:00`.
    pub(crate) fn fit(&self, start: &str) -> bool {
        if self.any() {
            return true;
        }
        let local = start
            .get(..16)
            .and_then(|text| text.parse::<DateTime>().ok());
        local.is_some_and(|local| {
            let (day, time) = (Weekday::of(local.date()), local.time());
            self.after.is_none_or(|after| time >= after)
                && self.before.is_none_or(|before| time < before)
                && (self.weekdays.is_empty() || self.weekdays.contains(&day))
        })
    }
}

#[cfg(test)]
mod tests {
    use jiff::civil::time;

    use super::*;

    #[test]
    fn knows_the_days_in_two_languages() {
        for (text, name) in [
            ("mo", "mon"),
            ("Tue", "tue"),
            ("di", "tue"),
            ("Mittwoch", "wed"),
            ("do", "thu"),
            ("fr", "fri"),
            (" saturday ", "sat"),
            ("so", "sun"),
        ] {
            assert_eq!(Weekday::parse(text).map(Weekday::name), Some(name));
        }
        for text in ["", "m", "xx", "mondays"] {
            assert_eq!(Weekday::parse(text), None, "{text}");
        }
    }

    #[test]
    fn fits_the_local_time() {
        let mut hours = Hours::default();
        assert!(hours.any() && hours.fit("anything"));
        hours.after = Some(time(17, 0, 0, 0));
        // A Thursday.
        let day = |time: &str| format!("2027-01-21T{time}:00.000+01:00");
        assert!(hours.fit(&day("17:00")) && hours.fit(&day("18:30")));
        assert!(!hours.fit(&day("16:59")) && !hours.fit("2027-01-21"));
        hours.before = Some(time(18, 0, 0, 0));
        assert!(hours.fit(&day("17:59")) && !hours.fit(&day("18:00")));
        hours.weekdays = vec![Weekday::Fri];
        assert!(!hours.fit(&day("17:30")));
        hours.weekdays.push(Weekday::Thu);
        assert!(hours.fit(&day("17:30")) && hours.check().is_ok());
        let json = serde_json::to_string(&hours).unwrap();
        let expected = r#"{"after":"17:00","before":"18:00","weekdays":["fri","thu"]}"#;
        assert_eq!(json, expected);
        assert_eq!(serde_json::from_str::<Hours>(&json).unwrap(), hours);
        hours.after = hours.before;
        assert!(hours.check().is_err());
    }
}
