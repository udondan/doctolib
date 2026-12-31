//! Patient ages and the age limits of appointment types.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{Lang, tr};

/// A patient's age as a range of months. A six-year-old is between 72 and 83
/// months old.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Age {
    from: u32,
    to: u32,
}

impl Age {
    /// Parses an age in years (`6`) or months (`18m`).
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let digits = text.trim_end_matches(|c: char| !c.is_ascii_digit());
        let number: u32 = digits.parse().ok()?;
        match text[digits.len()..].trim().to_lowercase().as_str() {
            "" | "y" | "year" | "years" if number <= 120 => Some(Self {
                from: number * 12,
                to: number * 12 + 11,
            }),
            "m" | "month" | "months" if number <= 1440 => Some(Self {
                from: number,
                to: number,
            }),
            _ => None,
        }
    }

    /// The age in words, e.g. `6 years` or `18 months`. Always English, because
    /// it's part of the JSON output. See [`Self::label`].
    pub fn text(self) -> String {
        Lang::En.within(|| self.label())
    }

    /// The age in words in the current language.
    pub fn label(self) -> String {
        if self.from == self.to {
            months(self.from)
        } else {
            years(self.from / 12)
        }
    }
}

/// Formats a number of years, e.g. `1 year` or `2 years`.
pub fn years(number: u32) -> String {
    match number {
        1 => tr!(en: "1 year", de: "1 Jahr", fr: "1 an", it: "1 anno"),
        // French uses the singular for zero.
        0 => tr!(en: "0 years", de: "0 Jahre", fr: "0 an", it: "0 anni"),
        _ => {
            tr!(en: "{number} years", de: "{number} Jahre", fr: "{number} ans", it: "{number} anni")
        }
    }
}

/// Formats a number of months, e.g. `1 month` or `18 months`.
pub fn months(number: u32) -> String {
    match number {
        1 => tr!(en: "1 month", de: "1 Monat", fr: "1 mois", it: "1 mese"),
        _ => {
            tr!(en: "{number} months", de: "{number} Monate", fr: "{number} mois", it: "{number} mesi")
        }
    }
}

/// Age limit that applies to an appointment type in some calendars.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct AgeLimit {
    /// `public` or `private` if the limit only applies to that insurance.
    pub insurance: Option<String>,
    pub agenda_ids: Vec<u64>,
    /// Minimum age in months.
    pub from_months: Option<u32>,
    /// Maximum age in months. 227 is the last month before a patient's 19th
    /// birthday.
    pub to_months: Option<u32>,
}

impl AgeLimit {
    /// Returns true only if a patient of this age definitely can't book.
    pub(crate) fn excludes(&self, age: Age) -> bool {
        self.from_months.is_some_and(|from| age.to < from)
            || self.to_months.is_some_and(|to| age.from > to)
    }

    /// Parses a rule that says who is refused: `gt` 18 `years` refuses
    /// everyone older than 18.
    pub(crate) fn read(
        insurance: Option<String>,
        agenda_ids: Vec<u64>,
        rule: &Refused,
    ) -> Option<Self> {
        let years = match rule.unit.as_str() {
            "years" | "year" => true,
            "months" | "month" => false,
            _ => return None,
        };
        let months = if years { rule.age * 12 } else { rule.age };
        let (from_months, to_months) = match rule.operator.as_str() {
            "lt" => (Some(months), None),
            // Patients qualify until the end of that year.
            "gt" => (None, Some(if years { months + 11 } else { months })),
            _ => return None,
        };
        Some(Self {
            insurance,
            agenda_ids,
            from_months,
            to_months,
        })
    }
}

/// An age that a practice refuses, in Doctolib's format.
#[derive(Deserialize)]
pub(crate) struct Refused {
    operator: String,
    age: u32,
    unit: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_years_and_months() {
        for (text, words) in [
            ("6", "6 years"),
            (" 40 years ", "40 years"),
            ("18m", "18 months"),
            ("1 Month", "1 month"),
            ("1", "1 year"),
        ] {
            assert_eq!(Age::parse(text).map(Age::text).as_deref(), Some(words));
        }
        let words = |lang: Lang, text| lang.within(|| Age::parse(text).unwrap().label());
        assert_eq!(words(Lang::De, "6"), "6 Jahre");
        assert_eq!(words(Lang::Fr, "0"), "0 an");
        assert_eq!(words(Lang::It, "18m"), "18 mesi");
        let json = Lang::De.within(|| Age::parse("6").unwrap().text());
        assert_eq!(json, "6 years");
        for text in ["", "six", "6 days", "121", "1441m", "-1", "m"] {
            assert_eq!(Age::parse(text), None, "{text}");
        }
    }

    #[test]
    fn applies_age_limits() {
        let limit = |operator: &str, age, unit: &str| {
            let rule = Refused {
                operator: operator.to_owned(),
                age,
                unit: unit.to_owned(),
            };
            AgeLimit::read(None, vec![1], &rule)
        };
        let refused =
            |limit: Option<AgeLimit>, age: &str| limit.unwrap().excludes(Age::parse(age).unwrap());
        // Refuses patients over 17, i.e. from their 18th birthday.
        assert!(!refused(limit("gt", 17, "years"), "17"));
        assert!(refused(limit("gt", 17, "years"), "18"));
        // Refuses patients under 35.
        assert!(refused(limit("lt", 35, "years"), "34"));
        assert!(!refused(limit("lt", 35, "years"), "35"));
        // Refuses babies over 8 months, which rules out only part of the first
        // year.
        assert!(!refused(limit("gt", 8, "months"), "8m"));
        assert!(refused(limit("gt", 8, "months"), "9m"));
        assert!(!refused(limit("gt", 8, "months"), "0"));
        assert!(refused(limit("gt", 8, "months"), "1"));
        assert_eq!(limit("gt", 8, "weeks"), None);
        assert_eq!(limit("eq", 8, "years"), None);
    }
}
