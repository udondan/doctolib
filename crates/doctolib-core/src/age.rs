//! The age of a patient, and which ages a kind of appointment is for.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The age of a patient in months. Somebody of 6 years can be 72 to 83 months
/// old.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Age {
    from: u32,
    to: u32,
}

impl Age {
    /// Reads an age in years, like `6`, or in months, like `18m`.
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

    /// The age in words, like `6 years` or `18 months`.
    pub fn text(self) -> String {
        if self.from == self.to {
            counted(self.from, "month")
        } else {
            counted(self.from / 12, "year")
        }
    }
}

/// A number with its unit, like `1 year` or `2 years`.
pub fn counted(number: u32, unit: &str) -> String {
    let plural = if number == 1 { "" } else { "s" };
    format!("{number} {unit}{plural}")
}

/// Ages that a practice wants for a kind of appointment in some calendars.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct AgeLimit {
    /// `public` or `private`, if it is only for patients with this insurance.
    pub insurance: Option<String>,
    pub agenda_ids: Vec<u64>,
    /// The youngest age in months.
    pub from_months: Option<u32>,
    /// The oldest age in months. 227 is the last month before the 19th
    /// birthday.
    pub to_months: Option<u32>,
}

impl AgeLimit {
    /// Whether somebody of this age cannot book, for sure.
    pub(crate) fn excludes(&self, age: Age) -> bool {
        self.from_months.is_some_and(|from| age.to < from)
            || self.to_months.is_some_and(|to| age.from > to)
    }

    /// Reads who is refused, like `gt` 18 `years`: everybody older than 18.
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
            // The whole year still counts.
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

/// The age that a practice refuses, as Doctolib says it.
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
        for text in ["", "six", "6 days", "121", "1441m", "-1", "m"] {
            assert_eq!(Age::parse(text), None, "{text}");
        }
    }

    #[test]
    fn knows_who_is_refused() {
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
        // Older than 17 years, which is from the 18th birthday on.
        assert!(!refused(limit("gt", 17, "years"), "17"));
        assert!(refused(limit("gt", 17, "years"), "18"));
        // Younger than 35 years.
        assert!(refused(limit("lt", 35, "years"), "34"));
        assert!(!refused(limit("lt", 35, "years"), "35"));
        // Older than 8 months. Not every baby in its first year is.
        assert!(!refused(limit("gt", 8, "months"), "8m"));
        assert!(refused(limit("gt", 8, "months"), "9m"));
        assert!(!refused(limit("gt", 8, "months"), "0"));
        assert!(refused(limit("gt", 8, "months"), "1"));
        assert_eq!(limit("gt", 8, "weeks"), None);
        assert_eq!(limit("eq", 8, "years"), None);
    }
}
