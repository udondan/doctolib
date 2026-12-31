//! The user's availability: times of day and days of the week.

use jiff::civil::{Date, DateTime, Time};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize, Serializer};

use crate::{Error, Lang, tr};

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
    /// English, German, French and Italian names, in the order of
    /// [`Self::ALL`].
    const NAMES: [[&str; 4]; 7] = [
        ["monday", "montag", "lundi", "lunedi"],
        ["tuesday", "dienstag", "mardi", "martedi"],
        ["wednesday", "mittwoch", "mercredi", "mercoledi"],
        ["thursday", "donnerstag", "jeudi", "giovedi"],
        ["friday", "freitag", "vendredi", "venerdi"],
        ["saturday", "samstag", "samedi", "sabato"],
        ["sunday", "sonntag", "dimanche", "domenica"],
    ];

    /// Parses a day from its name or an abbreviation, e.g. `fri`, `fr` or
    /// `Freitag`. `di` is Tuesday (Dienstag) and `do` is Thursday
    /// (Donnerstag); the French and Italian Sundays take three letters.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim().to_lowercase().replace('ì', "i");
        let starts = |names: &[&str; 4]| names.iter().any(|name| name.starts_with(&text));
        let at = Self::NAMES.iter().position(starts);
        at.filter(|_| text.len() >= 2).map(|at| Self::ALL[at])
    }

    pub fn name(self) -> &'static str {
        &Self::NAMES[self as usize][0][..3]
    }

    /// Abbreviation in the current language, e.g. `mon`, `Mo` or `lun.`.
    pub fn label(self) -> &'static str {
        let names = match Lang::current() {
            Lang::En => return self.name(),
            Lang::De => ["Mo", "Di", "Mi", "Do", "Fr", "Sa", "So"],
            Lang::Fr => ["lun.", "mar.", "mer.", "jeu.", "ven.", "sam.", "dim."],
            Lang::It => ["lun", "mar", "mer", "gio", "ven", "sab", "dom"],
        };
        names[self as usize]
    }

    fn of(day: Date) -> Self {
        let at = day.weekday().to_monday_zero_offset();
        Self::ALL[usize::try_from(at).unwrap_or_default()]
    }
}

/// Filters appointments by start time, in the practice's local time.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Hours {
    /// Earliest start time, inclusive, e.g. `17:00`.
    #[serde(serialize_with = "minute")]
    #[schemars(with = "Option<String>")]
    pub after: Option<Time>,
    /// Latest start time, exclusive.
    #[serde(serialize_with = "minute")]
    #[schemars(with = "Option<String>")]
    pub before: Option<Time>,
    /// Allowed days. Empty means any day.
    pub weekdays: Vec<Weekday>,
}

#[expect(clippy::ref_option, reason = "required by serde")]
fn minute<S: Serializer>(time: &Option<Time>, to: S) -> Result<S::Ok, S::Error> {
    let text = time.map(|time| time.strftime("%H:%M").to_string());
    text.serialize(to)
}

impl Hours {
    /// Whether every appointment matches.
    pub fn any(&self) -> bool {
        *self == Self::default()
    }

    /// Rejects ranges that no appointment could match.
    pub(crate) fn check(&self) -> Result<(), Error> {
        let empty = |(after, before)| after >= before;
        if self.after.zip(self.before).is_some_and(empty) {
            let message = tr!(
                en: "the `after` time must be earlier than the `before` time",
                de: "Die Uhrzeit von `after` muss vor der von `before` liegen",
                fr: "l'heure de `after` doit précéder celle de `before`",
                it: "l'orario di `after` deve precedere quello di `before`",
            );
            return Err(Error::InvalidInput(message));
        }
        Ok(())
    }

    /// Whether an appointment starting at this time matches, e.g.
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
    fn parses_days_in_all_languages() {
        for (text, name) in [
            ("mo", "mon"),
            ("Tue", "tue"),
            ("di", "tue"),
            ("Mittwoch", "wed"),
            ("do", "thu"),
            ("fr", "fri"),
            (" saturday ", "sat"),
            ("so", "sun"),
            ("lun", "mon"),
            ("Mercredi", "wed"),
            ("giovedì", "thu"),
            ("dim", "sun"),
            ("dom", "sun"),
        ] {
            assert_eq!(Weekday::parse(text).map(Weekday::name), Some(name));
        }
        for text in ["", "m", "xx", "mondays"] {
            assert_eq!(Weekday::parse(text), None, "{text}");
        }
    }

    #[test]
    fn abbreviates_days_in_all_languages() {
        for lang in Lang::ALL {
            for day in Weekday::ALL {
                let label = lang.within(|| day.label());
                assert_eq!(Weekday::parse(label.trim_end_matches('.')), Some(day));
            }
        }
        assert_eq!(Lang::De.within(|| Weekday::Sun.label()), "So");
    }

    #[test]
    fn compares_local_times() {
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
