//! Languages of the texts written by `doctolib` itself.
//!
//! [`tr!`](crate::tr) takes a text in all languages and returns it in the
//! current one. That's English unless the program calls [`Lang::set`].

use std::cell::Cell;
use std::sync::atomic::{AtomicU8, Ordering};

use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use serde::{Deserialize, Serialize};

use crate::Country;

/// A language `doctolib` is translated into.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    #[default]
    En,
    De,
    Fr,
    It,
}

/// The current language, as an index into [`Lang::ALL`].
static CURRENT: AtomicU8 = AtomicU8::new(0);

thread_local! {
    /// Takes precedence over [`CURRENT`] on this thread.
    static HERE: Cell<Option<Lang>> = const { Cell::new(None) };
}

impl Lang {
    /// All languages, in the order `tr!` expects them.
    pub const ALL: [Self; 4] = [Self::En, Self::De, Self::Fr, Self::It];

    /// Language code, e.g. `de`.
    pub fn code(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::De => "de",
            Self::Fr => "fr",
            Self::It => "it",
        }
    }

    /// Looks up a language by its code, e.g. `de`.
    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|lang| lang.code() == code)
    }

    /// The current language.
    pub fn current() -> Self {
        let usual = || Self::ALL[usize::from(CURRENT.load(Ordering::Relaxed))];
        HERE.get().unwrap_or_else(usual)
    }

    /// Changes the language of the whole program, including other threads.
    pub fn set(self) {
        CURRENT.store(self as u8, Ordering::Relaxed);
    }

    /// Runs `work` in this language. Other threads aren't affected.
    pub fn within<T>(self, work: impl FnOnce() -> T) -> T {
        let before = HERE.replace(Some(self));
        let result = work();
        HERE.set(before);
        result
    }

    /// Picks this language's text, in the order of [`Self::ALL`].
    #[doc(hidden)]
    pub fn choose(self, texts: [String; 4]) -> String {
        let [en, de, fr, it] = texts;
        match self {
            Self::En => en,
            Self::De => de,
            Self::Fr => fr,
            Self::It => it,
        }
    }

    /// Format of a date in this language, for `strftime`.
    fn day_format(self) -> &'static str {
        match self {
            Self::En => "%Y-%m-%d",
            Self::De => "%d.%m.%Y",
            Self::Fr | Self::It => "%d/%m/%Y",
        }
    }
}

/// The language of a country's Doctolib site.
impl From<Country> for Lang {
    fn from(country: Country) -> Self {
        match country {
            Country::Germany => Self::De,
            Country::France => Self::Fr,
            Country::Italy => Self::It,
        }
    }
}

/// Formats a text in the current language. All four are required and can
/// contain variables, e.g. `{name}`.
///
/// ```
/// use doctolib_core::{Lang, tr};
///
/// let count = 3;
/// let text = Lang::De.within(|| {
///     tr!(
///         en: "{count} results",
///         de: "{count} Ergebnisse",
///         fr: "{count} résultats",
///         it: "{count} risultati",
///     )
/// });
/// assert_eq!(text, "3 Ergebnisse");
/// ```
#[macro_export]
macro_rules! tr {
    (en: $en:literal, de: $de:literal, fr: $fr:literal, it: $it:literal $(,)?) => {
        $crate::Lang::current().choose([
            ::std::format!($en),
            ::std::format!($de),
            ::std::format!($fr),
            ::std::format!($it),
        ])
    };
}

/// Formats a date in the current language, e.g. `2027-01-31` or `31.01.2027`.
pub fn day(date: Date) -> String {
    date.strftime(Lang::current().day_format()).to_string()
}

/// Formats a point in time in the current language. English texts use UTC, as
/// in JSON, the others local time.
pub(crate) fn moment(time: Timestamp) -> String {
    let lang = Lang::current();
    if lang == Lang::En {
        return time.to_string();
    }
    let format = format!("{} %H:%M", lang.day_format());
    let local = TimeZone::system().to_datetime(time);
    local.strftime(&format).to_string()
}

/// Formats a number in the current language, i.e. with a decimal comma except
/// in English.
pub fn number(number: impl std::fmt::Display) -> String {
    let text = number.to_string();
    match Lang::current() {
        Lang::En => text,
        _ => text.replace('.', ","),
    }
}

/// Rewrites a date at the start of a text from any format that [`day`] uses to
/// `2027-01-31`. Returns other texts unchanged.
pub fn iso(text: &str) -> String {
    let text = text.trim();
    let (day, rest) = text.split_at_checked(10).unwrap_or((text, ""));
    let read = |lang: &Lang| Date::strptime(lang.day_format(), day).ok();
    match Lang::ALL.iter().find_map(read) {
        Some(day) => format!("{day}{rest}"),
        None => text.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speaks_the_language_of_the_country() {
        for country in Country::ALL {
            assert_eq!(Lang::from(country).code(), country.code());
        }
        for lang in Lang::ALL {
            assert_eq!(Lang::from_code(lang.code()), Some(lang));
            let json = serde_json::to_value(lang).unwrap();
            assert_eq!(json, lang.code());
        }
        assert_eq!(Lang::from_code("es"), None);
    }

    #[test]
    fn switches_only_this_thread_temporarily() {
        let code = || tr!(en: "en", de: "de", fr: "fr", it: "it");
        // Tests share this, so don't change it.
        Lang::En.set();
        assert_eq!(code(), "en");
        for lang in Lang::ALL {
            let (here, there) = lang.within(|| (code(), std::thread::spawn(code).join().unwrap()));
            assert_eq!((&*here, &*there), (lang.code(), "en"));
        }
        assert_eq!(code(), "en");
    }

    #[test]
    fn formats_dates_and_numbers() {
        let date = jiff::civil::date(2027, 1, 31);
        let time: Timestamp = "2027-01-31T12:00:00Z".parse().unwrap();
        for (lang, expected, price) in [
            (Lang::En, "2027-01-31", "1.5"),
            (Lang::De, "31.01.2027", "1,5"),
            (Lang::Fr, "31/01/2027", "1,5"),
            (Lang::It, "31/01/2027", "1,5"),
        ] {
            let (day, moment, number) = lang.within(|| (day(date), moment(time), number(1.5)));
            assert_eq!((&*day, &*number), (expected, price));
            // The local time depends on the computer.
            assert_eq!(moment.len(), if lang == Lang::En { 20 } else { 16 });
            assert_eq!(iso(&format!(" {day} 09:00")), "2027-01-31 09:00");
        }
        for other in ["", "2027-01-31T09:00", "31.02.2027", "abc-7", "Überübüüüü"] {
            assert_eq!(iso(other), other);
        }
    }
}
