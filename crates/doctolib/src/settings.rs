//! The settings of the user, which apply when a command does not say
//! otherwise, and `doctolib config`, which shows and changes them.
//!
//! ```toml
//! country = "de"
//! insurance = "public"
//! languages = ["en"]
//! place = "Musterstadt"
//! ```
//!
//! The file never has secrets: the sign-in is in the keychain.

use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, ensure};
use clap::ValueEnum as _;
use doctolib_core::{
    Country, Error, Hours, Insurance, MAX_RADIUS, SECTORS, SearchQuery, Weekday, dirs,
};
use jiff::civil::Time;
use serde::{Deserialize, Serialize};

use crate::output::{self, Format};

/// The variable that names another file.
pub(crate) const ENV_FILE: &str = "DOCTOLIB_CONFIG";

/// The names of the settings.
pub(crate) const KEYS: [&str; 13] = [
    "country",
    "insurance",
    "languages",
    "place",
    "radius",
    "after",
    "before",
    "weekdays",
    "sectors",
    "output",
    AGENT_LOGIN,
    AGENT_BOOKING,
    AGENT_DOCUMENTS,
];

/// Whether agents can sign in. Only the user can set it.
pub(crate) const AGENT_LOGIN: &str = "agent_login";
/// Whether agents can book and cancel over MCP. Only the user can set it.
pub(crate) const AGENT_BOOKING: &str = "agent_booking";
/// Whether agents can list and save documents over MCP. Only the user can set
/// it.
pub(crate) const AGENT_DOCUMENTS: &str = "agent_documents";

/// The contents of the file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Settings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) country: Option<Country>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) insurance: Option<Insurance>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) languages: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) place: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) radius: Option<u32>,
    /// Like `17:00`.
    #[serde(skip_serializing_if = "Option::is_none")]
    after: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    before: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    weekdays: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) sectors: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) output: Option<Format>,
    #[serde(skip_serializing_if = "Option::is_none")]
    agent_login: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    agent_booking: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    agent_documents: Option<bool>,
}

fn invalid(message: String) -> anyhow::Error {
    Error::InvalidInput(message).into()
}

/// The parts of a list like `en, tr`.
fn list(value: &str) -> Vec<String> {
    let parts = value.split(',').map(|part| part.trim().to_lowercase());
    parts.filter(|part| !part.is_empty()).collect()
}

/// Reads a time of the day, like `17:00` or `17`.
pub(crate) fn clock(text: &str) -> Result<Time, String> {
    let text = text.trim();
    let hour = (text.len() <= 2).then(|| format!("{text}:00"));
    let time = Time::strptime("%H:%M", hour.as_deref().unwrap_or(text));
    time.map_err(|_| "it has to be like 17:00".to_owned())
}

/// Replaces a file at once, so that a failure leaves the old one.
pub(crate) fn replace(path: &Path, text: &str) -> anyhow::Result<()> {
    // A link stays one, for those who keep the file elsewhere.
    let path = &fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let temporary = path.with_extension("tmp");
    let write = || {
        fs::create_dir_all(path.parent().unwrap_or(Path::new("")))?;
        fs::write(&temporary, text)?;
        fs::rename(&temporary, path)
    };
    write().with_context(|| format!("cannot write {}", path.display()))
}

impl Settings {
    /// The file: the one [`ENV_FILE`] names, else `config.toml` in the
    /// directory of the configuration.
    pub(crate) fn path(env: &impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
        let named = env(ENV_FILE).filter(|path| !path.is_empty());
        let usual = || dirs::config().map(|dir| dir.join("config.toml"));
        named.map(PathBuf::from).or_else(usual)
    }

    /// The settings in effect, none without a file.
    pub(crate) fn load(env: &impl Fn(&str) -> Option<String>) -> anyhow::Result<Self> {
        Self::path(env).map_or_else(|| Ok(Self::default()), |path| Self::read(&path))
    }

    fn read(path: &Path) -> anyhow::Result<Self> {
        let text = match fs::read_to_string(path) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            text => text.with_context(|| format!("cannot read {}", path.display()))?,
        };
        let settings: Self = toml::from_str(&text)
            .with_context(|| format!("{} is not a valid configuration", path.display()))?;
        // The file can be edited by hand, so its values are set like others.
        let mut checked = Self::default();
        for key in KEYS {
            if let Some(value) = settings.get(key) {
                let set = checked.set(key, &value);
                set.with_context(|| format!("{} is not valid", path.display()))?;
            }
        }
        Ok(checked)
    }

    fn write(&self, path: &Path) -> anyhow::Result<()> {
        replace(path, &toml::to_string(self)?)
    }

    /// The value of a setting as text, if it is set.
    fn get(&self, key: &str) -> Option<String> {
        let list = |values: &[String]| Some(values.join(",")).filter(|text| !text.is_empty());
        match key {
            "country" => self.country.map(|country| country.code().to_owned()),
            "insurance" => self.insurance.map(|insurance| insurance.name().to_owned()),
            "languages" => list(&self.languages),
            "place" => self.place.clone(),
            "radius" => self.radius.map(|km| km.to_string()),
            "after" => self.after.clone(),
            "before" => self.before.clone(),
            "weekdays" => list(&self.weekdays),
            "sectors" => list(&self.sectors),
            AGENT_LOGIN => self.agent_login.map(switch),
            AGENT_BOOKING => self.agent_booking.map(switch),
            AGENT_DOCUMENTS => self.agent_documents.map(switch),
            _ => self.output.map(|format| format.name().to_owned()),
        }
    }

    /// Sets a setting from text, after checking it.
    fn set(&mut self, key: &str, value: &str) -> anyhow::Result<()> {
        let value = value.trim();
        let wrong = |expected: &str| invalid(format!("{key} must be {expected}, not {value:?}"));
        match key {
            "country" => {
                let country = Country::from_code(value);
                self.country = Some(country.ok_or_else(|| wrong("de, fr or it"))?);
            }
            "insurance" => {
                let insurance = Insurance::from_name(value);
                self.insurance = Some(insurance.ok_or_else(|| wrong("public or private"))?);
            }
            "languages" => {
                let languages = list(value);
                let code = |code: &String| {
                    matches!(code.len(), 2 | 3) && code.chars().all(|c| c.is_ascii_lowercase())
                };
                ensure!(
                    !languages.is_empty() && languages.iter().all(code),
                    wrong("codes like en,tr")
                );
                self.languages = languages;
            }
            "place" => {
                ensure!(
                    !value.is_empty(),
                    wrong("a town, a postal code or an address")
                );
                self.place = Some(value.to_owned());
            }
            "radius" => {
                let km = value.trim_end_matches("km").trim_end().parse();
                let km = km.ok().filter(|km| (1..=MAX_RADIUS).contains(km));
                let expected = || wrong(&format!("a number of km, 1 to {MAX_RADIUS}"));
                self.radius = Some(km.ok_or_else(expected)?);
            }
            "after" | "before" => {
                let time = clock(value).map_err(|_| wrong("a time like 17:00"))?;
                let time = Some(time.strftime("%H:%M").to_string());
                if key == "after" {
                    self.after = time;
                } else {
                    self.before = time;
                }
            }
            "weekdays" => {
                let days = list(value);
                let days = days.iter().map(|day| Weekday::parse(day));
                let days: Option<Vec<_>> = days.map(|day| Some(day?.name().to_owned())).collect();
                let days = days.filter(|days| !days.is_empty());
                self.weekdays = days.ok_or_else(|| wrong("days like mon,wed,fri"))?;
            }
            "sectors" => {
                let sectors = list(value);
                let known = |sector: &String| SECTORS.contains(&sector.as_str());
                ensure!(
                    !sectors.is_empty() && sectors.iter().all(known),
                    wrong(&format!("some of {}", SECTORS.join(", ")))
                );
                self.sectors = sectors;
            }
            AGENT_LOGIN | AGENT_BOOKING | AGENT_DOCUMENTS => {
                ensure!(matches!(value, "on" | "off"), wrong("on or off"));
                *self.agents(key) = Some(value == "on");
            }
            _ => {
                let format = Format::from_str(value, true).ok();
                // Most commands have no appointments for a calendar.
                let format = format.filter(|format| *format != Format::Ics);
                self.output = Some(format.ok_or_else(|| wrong("text, json or yaml"))?);
            }
        }
        Ok(())
    }

    fn unset(&mut self, key: &str) {
        match key {
            "country" => self.country = None,
            "insurance" => self.insurance = None,
            "languages" => self.languages.clear(),
            "place" => self.place = None,
            "radius" => self.radius = None,
            "after" => self.after = None,
            "before" => self.before = None,
            "weekdays" => self.weekdays.clear(),
            "sectors" => self.sectors.clear(),
            AGENT_LOGIN | AGENT_BOOKING | AGENT_DOCUMENTS => *self.agents(key) = None,
            _ => self.output = None,
        }
    }

    /// One of the settings for agents.
    fn agents(&mut self, key: &str) -> &mut Option<bool> {
        match key {
            AGENT_BOOKING => &mut self.agent_booking,
            AGENT_DOCUMENTS => &mut self.agent_documents,
            _ => &mut self.agent_login,
        }
    }

    /// Whether a setting for agents is on.
    pub(crate) fn allows(&self, key: &str) -> bool {
        self.get(key).is_some_and(|value| value == "on")
    }

    /// The country in effect, `chosen` by an option or the environment.
    pub(crate) fn country(&self, chosen: Option<Country>) -> Country {
        chosen.or(self.country).unwrap_or_default()
    }

    /// Fills in what the command leaves open of a search, and returns the
    /// names of the settings that it used.
    ///
    /// The place of the settings is in the country of the settings.
    pub(crate) fn search(
        &self,
        given: Given,
        country: Country,
        query: &mut SearchQuery,
    ) -> Result<Vec<&'static str>, Error> {
        let mut used = Vec::new();
        query.place = if let Some(place) = given.place {
            place
        } else {
            let usual = self.place.clone().filter(|_| country == self.country(None));
            used.push("place");
            usual.ok_or_else(|| {
                let message = "no place given: add one to the command, or set a default with \
                               `doctolib config set place <place>`";
                Error::InvalidInput(message.to_owned())
            })?
        };
        query.languages = given.languages.unwrap_or_else(|| {
            used.push("languages");
            self.languages.clone()
        });
        // 0 turns the one of the settings off.
        query.radius = if let Some(km) = given.radius {
            Some(km).filter(|km| *km > 0)
        } else {
            used.push("radius");
            self.radius
        };
        query.sectors = given.sectors.unwrap_or_else(|| match country {
            Country::France => {
                used.push("sectors");
                self.sectors.clone()
            }
            _ => Vec::new(),
        });
        Ok(used)
    }

    /// The insurance, `chosen` by the command, else the one of the settings,
    /// which is added to `used`. Only Germany has any.
    pub(crate) fn insurance(
        &self,
        chosen: Option<Insurance>,
        country: Country,
        used: &mut Vec<&'static str>,
    ) -> Option<Insurance> {
        if chosen.is_some() || country != Country::Germany {
            return chosen;
        }
        used.push("insurance");
        self.insurance
    }

    /// When the user has time, `chosen` by the command or else by the settings.
    /// A command with one of the times replaces both.
    pub(crate) fn hours(&self, chosen: Hours, used: &mut Vec<&'static str>) -> Hours {
        let Hours {
            after,
            before,
            weekdays,
        } = chosen;
        let time = |text: &Option<String>| clock(text.as_deref()?).ok();
        let (after, before) = if after.is_none() && before.is_none() {
            used.extend(["after", "before"]);
            (time(&self.after), time(&self.before))
        } else {
            (after, before)
        };
        let weekdays = if weekdays.is_empty() {
            used.push("weekdays");
            let days = self.weekdays.iter();
            days.filter_map(|day| Weekday::parse(day)).collect()
        } else {
            weekdays
        };
        Hours {
            after,
            before,
            weekdays,
        }
    }

    /// Names the settings that a command used, so that nobody misses results
    /// without knowing why. `None` if none of them is set.
    pub(crate) fn note(&self, used: &[&str]) -> Option<String> {
        let set = used
            .iter()
            .filter_map(|key| Some(format!("{key} {}", self.get(key)?)));
        let set = set.collect::<Vec<_>>().join("; ");
        (!set.is_empty()).then(|| format!("from your settings: {set}"))
    }
}

/// What a command says about a search. `None` leaves it to the settings, and
/// an empty list means no filter.
#[derive(Debug, Default)]
pub(crate) struct Given {
    pub(crate) place: Option<String>,
    pub(crate) languages: Option<Vec<String>>,
    pub(crate) radius: Option<u32>,
    pub(crate) sectors: Option<Vec<String>>,
}

/// `doctolib config`.
#[derive(Debug, clap::Subcommand)]
pub(crate) enum ConfigCommand {
    /// Show the settings and where they come from. The default.
    Show,
    /// Print the value of one setting. Prints nothing if it is unset.
    Get {
        #[arg(value_parser = KEYS)]
        key: String,
    },
    /// Set a setting, like `insurance public` or `languages en,tr`.
    Set {
        #[arg(value_parser = KEYS)]
        key: String,
        value: String,
    },
    /// Remove a setting.
    Unset {
        #[arg(value_parser = KEYS)]
        key: String,
    },
    /// Print the path of the file.
    Path,
}

/// The value of a setting that is on or off.
fn switch(on: bool) -> String {
    if on { "on" } else { "off" }.to_owned()
}

/// Refuses what only the user can do, who has a `terminal`.
pub(crate) fn check(command: &ConfigCommand, terminal: bool) -> anyhow::Result<()> {
    if let ConfigCommand::Set { key, .. } = command {
        let own = [AGENT_LOGIN, AGENT_BOOKING, AGENT_DOCUMENTS].contains(&&**key);
        let message = || format!("only the user can set {key}, in a terminal");
        ensure!(terminal || !own, invalid(message()));
    }
    Ok(())
}

/// A setting in effect.
#[derive(Debug, Serialize)]
struct Shown {
    key: &'static str,
    value: Option<String>,
    /// `environment`, `file` or `default`; `None` if it is unset.
    source: Option<&'static str>,
}

/// The settings in effect. `env` has some of them too.
fn shown(settings: &Settings, env: &impl Fn(&str) -> Option<String>) -> Vec<Shown> {
    let setting = |key: &'static str| {
        let variable = match key {
            "country" => "DOCTOLIB_COUNTRY",
            "output" => "DOCTOLIB_OUTPUT",
            _ => "",
        };
        let environment = env(variable).filter(|value| !value.is_empty());
        let default = (key == "country").then(|| Country::default().code().to_owned());
        let (value, source) = match (environment, settings.get(key), default) {
            (Some(value), ..) => (Some(value), Some("environment")),
            (_, Some(value), _) => (Some(value), Some("file")),
            (.., Some(value)) => (Some(value), Some("default")),
            _ => (None, None),
        };
        Shown { key, value, source }
    };
    KEYS.map(setting).into()
}

pub(crate) fn run(
    command: ConfigCommand,
    env: &impl Fn(&str) -> Option<String>,
    format: Format,
    out: &mut impl Write,
) -> anyhow::Result<()> {
    let path = Settings::path(env).context("the home directory is unknown: set DOCTOLIB_CONFIG")?;
    // A file that is not valid can still be found.
    if let ConfigCommand::Path = command {
        return Ok(writeln!(out, "{}", path.display())?);
    }
    let mut settings = Settings::read(&path)?;
    match command {
        ConfigCommand::Set { key, value } => {
            settings.set(&key, &value)?;
            settings.write(&path)?;
            let value = settings.get(&key).unwrap_or_default();
            writeln!(out, "{key} is now {value}")?;
        }
        ConfigCommand::Unset { key } => {
            settings.unset(&key);
            settings.write(&path)?;
            writeln!(out, "{key} is now unset")?;
        }
        ConfigCommand::Get { key } => {
            if let Some(value) = settings.get(&key) {
                writeln!(out, "{value}")?;
            }
        }
        ConfigCommand::Show | ConfigCommand::Path => {
            output::show(&shown(&settings, env), format, out, |list, out| {
                for Shown { key, value, source } in list {
                    let value = value.as_deref().unwrap_or("-");
                    let source = source.map_or(String::new(), |source| format!("  ({source})"));
                    writeln!(out, "{key:<16} {value}{source}")?;
                }
                writeln!(out, "\nfile: {}", path.display())?;
                Ok(())
            })?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs a command with the file in `dir`, and returns what it prints.
    fn config(dir: &Path, command: ConfigCommand) -> anyhow::Result<String> {
        let file = dir.join("sub/config.toml").display().to_string();
        let env = |name: &str| match name {
            ENV_FILE => Some(file.clone()),
            "DOCTOLIB_OUTPUT" => Some("yaml".to_owned()),
            _ => None,
        };
        let mut out = Vec::new();
        run(command, &env, Format::Text, &mut out)?;
        Ok(String::from_utf8(out)?)
    }

    fn set(key: &str, value: &str) -> ConfigCommand {
        ConfigCommand::Set {
            key: key.to_owned(),
            value: value.to_owned(),
        }
    }

    #[test]
    fn stores_the_settings() {
        let dir = tempfile::tempdir().unwrap();
        for (key, value, stored) in [
            ("country", "fr", "fr"),
            ("insurance", "public", "public"),
            ("languages", " EN, tr,", "en,tr"),
            ("place", " Musterstadt ", "Musterstadt"),
            ("sectors", "contracted_1", "contracted_1"),
            ("radius", "10 km", "10"),
            ("after", "9", "09:00"),
            ("before", "18:30", "18:30"),
            ("weekdays", "Mo, fr", "mon,fri"),
            ("output", "text", "text"),
            ("output", "yaml", "yaml"),
            ("output", "JSON", "json"),
            ("agent_login", "off", "off"),
            ("agent_login", "on", "on"),
            ("agent_booking", "on", "on"),
            ("agent_documents", "on", "on"),
        ] {
            let done = config(dir.path(), set(key, value)).unwrap();
            assert_eq!(done, format!("{key} is now {stored}\n"));
            let get = ConfigCommand::Get {
                key: key.to_owned(),
            };
            assert_eq!(config(dir.path(), get).unwrap(), format!("{stored}\n"));
        }
        let file = dir.path().join("sub/config.toml");
        let settings = Settings::read(&file).unwrap();
        assert_eq!(
            settings.note(&["place", "languages"]).unwrap(),
            "from your settings: place Musterstadt; languages en,tr"
        );
        let shown = config(dir.path(), ConfigCommand::Show).unwrap();
        assert!(
            shown.starts_with("country          fr  (file)\n"),
            "{shown}"
        );
        assert!(
            shown.contains("output           yaml  (environment)\n"),
            "{shown}"
        );
        let path = config(dir.path(), ConfigCommand::Path).unwrap();
        assert!(shown.ends_with(&format!("\nfile: {path}")), "{shown}");

        for key in KEYS {
            let key = key.to_owned();
            config(dir.path(), ConfigCommand::Unset { key }).unwrap();
        }
        assert_eq!(fs::read_to_string(&file).unwrap(), "");
        let shown = config(dir.path(), ConfigCommand::Show).unwrap();
        assert!(
            shown.starts_with("country          de  (default)\ninsurance        -\n"),
            "{shown}"
        );
        let key = "place".to_owned();
        assert_eq!(config(dir.path(), ConfigCommand::Get { key }).unwrap(), "");
    }

    #[test]
    fn leaves_the_sign_in_of_agents_to_the_user() {
        let own = set("agent_login", "on");
        assert!(check(&own, true).is_ok());
        assert!(check(&set("place", "x"), false).is_ok());
        let error = check(&own, false).unwrap_err();
        assert_eq!(output::failure(&error).status, "invalid_input");
    }

    #[test]
    fn refuses_wrong_values() {
        let dir = tempfile::tempdir().unwrap();
        for (key, value) in [
            ("country", "at"),
            ("insurance", "none"),
            ("languages", "english"),
            ("languages", ","),
            ("place", " "),
            ("radius", "0"),
            ("after", "25:00"),
            ("before", "noon"),
            ("weekdays", "mon,x"),
            ("weekdays", ","),
            ("radius", "far"),
            ("sectors", "1"),
            ("output", "xml"),
            ("output", "ics"),
            ("agent_login", "yes"),
        ] {
            let error = config(dir.path(), set(key, value)).unwrap_err();
            assert_eq!(output::failure(&error).status, "invalid_input", "{key}");
            assert!(error.to_string().starts_with(&format!("{key} must be ")));
        }
        assert!(!dir.path().join("sub").exists());
    }

    #[test]
    fn reports_files_it_cannot_use() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config.toml");
        for text in [
            "nonsense",
            "password = 'x'",
            "country = 'at'",
            "languages = ['english']",
        ] {
            fs::write(&file, text).unwrap();
            let error = Settings::read(&file).unwrap_err();
            assert!(error.to_string().contains("valid"), "{text}: {error}");
        }
        // What is written differently counts like with `config set`.
        fs::write(&file, "languages = ['EN, tr']\nsectors = ['CONTRACTED_1']").unwrap();
        let settings = Settings::read(&file).unwrap();
        assert_eq!(settings.languages, ["en", "tr"]);
        assert_eq!(settings.sectors, ["contracted_1"]);
        assert!(Settings::read(dir.path()).is_err());
        assert!(Settings::default().write(&file.join("x")).is_err());
    }

    #[test]
    fn knows_when_the_user_has_time() {
        let mut settings = Settings::default();
        for (key, value) in [("after", "17:00"), ("weekdays", "fr")] {
            settings.set(key, value).unwrap();
        }
        let mut used = Vec::new();
        let hours = settings.hours(Hours::default(), &mut used);
        assert_eq!(
            settings.note(&used).unwrap(),
            "from your settings: after 17:00; weekdays fri"
        );
        assert_eq!(hours.after, Some(clock("17").unwrap()));
        assert_eq!(hours.weekdays, [Weekday::Fri]);
        // One time replaces both, so that they cannot contradict each other.
        let chosen = Hours {
            before: Some(clock("12:00").unwrap()),
            weekdays: vec![Weekday::Mon],
            ..Hours::default()
        };
        used.clear();
        assert_eq!(settings.hours(chosen.clone(), &mut used), chosen);
        assert_eq!(used, [""; 0]);
    }

    #[test]
    fn applies_only_where_it_fits() {
        let settings = Settings {
            country: Some(Country::France),
            insurance: Some(Insurance::Public),
            place: Some("Lyon".to_owned()),
            languages: vec!["en".to_owned()],
            sectors: vec!["contracted_1".to_owned()],
            radius: Some(10),
            ..Settings::default()
        };
        let (fr, de) = (Country::France, Country::Germany);
        assert_eq!(settings.country(None), fr);
        assert_eq!(settings.country(Some(de)), de);

        let mut query = SearchQuery::default();
        let used = settings.search(Given::default(), fr, &mut query).unwrap();
        assert_eq!(used, ["place", "languages", "radius", "sectors"]);
        assert_eq!(query.radius, Some(10));
        assert_eq!(query.place, "Lyon");
        assert_eq!(query.languages, ["en"]);
        assert_eq!(query.sectors, ["contracted_1"]);

        // Lyon is not in Germany.
        let error = settings.search(Given::default(), de, &mut query);
        assert_eq!(error.unwrap_err().status(), "invalid_input");

        // An empty list switches the filter off, and Germany has no sectors.
        let given = Given {
            place: Some("Musterstadt".to_owned()),
            languages: Some(Vec::new()),
            radius: Some(0),
            sectors: None,
        };
        let used = settings.search(given, de, &mut query).unwrap();
        assert_eq!(used, [""; 0]);
        assert_eq!(query.place, "Musterstadt");
        assert!(query.languages.is_empty() && query.sectors.is_empty());
        assert_eq!(query.radius, None);

        let mut used = Vec::new();
        let private = Some(Insurance::Private);
        assert_eq!(settings.insurance(None, fr, &mut used), None);
        assert_eq!(settings.insurance(private, de, &mut used), private);
        assert_eq!(settings.note(&used), None);
        let usual = settings.insurance(None, de, &mut used);
        assert_eq!(usual, Some(Insurance::Public));
        let note = settings.note(&used).unwrap();
        assert_eq!(note, "from your settings: insurance public");
        assert_eq!(Settings::default().note(&used), None);
    }

    #[test]
    fn has_a_usual_place() {
        let path = Settings::path(&|_| None).unwrap();
        assert!(path.ends_with("config.toml"));
        assert!(path.display().to_string().contains("doctolib"));
    }
}
