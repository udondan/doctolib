//! The user's settings, which are defaults for command options, and the
//! `doctolib config` command that manages them.
//!
//! ```toml
//! country = "de"
//! insurance = "public"
//! languages = ["en"]
//! location = "Musterstadt"
//! ```
//!
//! The file never contains secrets. The sign-in is stored in the keychain.

use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, ensure};
use clap::ValueEnum as _;
use doctolib_core::{
    Country, Error, Hours, Insurance, Lang, MAX_RADIUS, SECTORS, SearchQuery, Weekday, dirs, tr,
};
use jiff::civil::Time;
use serde::{Deserialize, Serialize};

use crate::output::{self, Format};

/// Environment variable with the path of an alternative file.
pub(crate) const ENV_FILE: &str = "DOCTOLIB_CONFIG";

/// Environment variable with the language.
pub(crate) const ENV_LANG: &str = "DOCTOLIB_LANG";

/// Names of all settings.
pub(crate) const KEYS: [&str; 14] = [
    "country",
    "insurance",
    "languages",
    "location",
    "radius",
    "after",
    "before",
    "weekdays",
    "sectors",
    LANG,
    "output",
    AGENT_LOGIN,
    AGENT_BOOKING,
    AGENT_DOCUMENTS,
];

/// Language of the texts. Defaults to that of the site.
const LANG: &str = "lang";
/// Whether agents may sign in. Only the user can enable it.
pub(crate) const AGENT_LOGIN: &str = "agent_login";
/// Whether agents may book and cancel via MCP. Only the user can enable it.
pub(crate) const AGENT_BOOKING: &str = "agent_booking";
/// Whether agents may list and download documents via MCP. Only the user can
/// enable it.
pub(crate) const AGENT_DOCUMENTS: &str = "agent_documents";

/// Contents of the settings file.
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
    #[serde(alias = "place")]
    pub(crate) location: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) radius: Option<u32>,
    /// A time such as `17:00`.
    #[serde(skip_serializing_if = "Option::is_none")]
    after: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    before: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    weekdays: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) sectors: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) lang: Option<Lang>,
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

pub(crate) fn homeless() -> String {
    tr!(
        en: "the home directory is unknown",
        de: "Das Home-Verzeichnis ist unbekannt",
        fr: "le répertoire personnel est inconnu",
        it: "la cartella home è sconosciuta",
    )
}

pub(crate) fn unreadable(path: &Path) -> String {
    let path = path.display();
    tr!(
        en: "can't read {path}",
        de: "{path} lässt sich nicht lesen",
        fr: "impossible de lire {path}",
        it: "impossibile leggere {path}",
    )
}

pub(crate) fn broken(path: &Path) -> String {
    let path = path.display();
    tr!(
        en: "{path} is invalid",
        de: "{path} ist ungültig",
        fr: "{path} n'est pas valide",
        it: "{path} non è valido",
    )
}

/// Splits a list such as `en, tr`.
fn list(value: &str) -> Vec<String> {
    let parts = value.split(',').map(|part| part.trim().to_lowercase());
    parts.filter(|part| !part.is_empty()).collect()
}

/// Parses a time of day such as `17:00` or `17`.
pub(crate) fn clock(text: &str) -> Result<Time, String> {
    let text = text.trim();
    let hour = (text.len() <= 2).then(|| format!("{text}:00"));
    let time = Time::strptime("%H:%M", hour.as_deref().unwrap_or(text));
    time.map_err(|_| {
        tr!(
            en: "expected a time like 17:00",
            de: "Erwartet wird eine Uhrzeit wie 17:00",
            fr: "une heure comme 17:00 est attendue",
            it: "è previsto un orario come 17:00",
        )
    })
}

/// Replaces a file atomically, so that the old one survives if something
/// fails.
pub(crate) fn replace(path: &Path, text: &str) -> anyhow::Result<()> {
    // Follow symlinks, for users who keep the file elsewhere.
    let path = &fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let temporary = path.with_extension("tmp");
    let write = || {
        fs::create_dir_all(path.parent().unwrap_or(Path::new("")))?;
        fs::write(&temporary, text)?;
        fs::rename(&temporary, path)
    };
    write().with_context(|| {
        let path = path.display();
        tr!(
            en: "can't write {path}",
            de: "{path} lässt sich nicht schreiben",
            fr: "impossible d'écrire {path}",
            it: "impossibile scrivere {path}",
        )
    })
}

/// Describes the values a setting accepts.
fn expected(key: &str) -> String {
    match key {
        "country" => tr!(
            en: "de, fr or it",
            de: "de, fr oder it",
            fr: "de, fr ou it",
            it: "de, fr o it",
        ),
        "insurance" => tr!(
            en: "public or private",
            de: "public oder private",
            fr: "public ou private",
            it: "public o private",
        ),
        "languages" => tr!(
            en: "language codes such as en,tr",
            de: "Sprachcodes wie en,tr",
            fr: "une liste de codes de langue comme en,tr",
            it: "un elenco di codici lingua come en,tr",
        ),
        "location" => tr!(
            en: "a town, postal code or address",
            de: "ein Ort, eine Postleitzahl oder eine Adresse",
            fr: "une ville, un code postal ou une adresse",
            it: "una città, un codice postale o un indirizzo",
        ),
        "radius" => tr!(
            en: "a number of km between 1 and {MAX_RADIUS}",
            de: "eine Anzahl Kilometer von 1 bis {MAX_RADIUS}",
            fr: "un nombre de km compris entre 1 et {MAX_RADIUS}",
            it: "un numero di km tra 1 e {MAX_RADIUS}",
        ),
        "after" | "before" => tr!(
            en: "a time such as 17:00",
            de: "eine Uhrzeit wie 17:00",
            fr: "une heure comme 17:00",
            it: "un orario come 17:00",
        ),
        "weekdays" => tr!(
            en: "days such as mon,wed,fri",
            de: "Tage wie mo,mi,fr",
            fr: "une liste de jours comme lun,mer,ven",
            it: "un elenco di giorni come lun,mer,ven",
        ),
        "sectors" => {
            let all = SECTORS.join(", ");
            tr!(
                en: "one or more of {all}",
                de: "einer oder mehrere dieser Werte: {all}",
                fr: "une ou plusieurs de ces valeurs : {all}",
                it: "uno o più di questi valori: {all}",
            )
        }
        LANG => tr!(
            en: "en, de, fr or it",
            de: "en, de, fr oder it",
            fr: "en, de, fr ou it",
            it: "en, de, fr o it",
        ),
        AGENT_LOGIN | AGENT_BOOKING | AGENT_DOCUMENTS => tr!(
            en: "on or off",
            de: "on oder off",
            fr: "on ou off",
            it: "on o off",
        ),
        _ => tr!(
            en: "text, json or yaml",
            de: "text, json oder yaml",
            fr: "text, json ou yaml",
            it: "text, json o yaml",
        ),
    }
}

impl Settings {
    /// Path of the settings file: from [`ENV_FILE`], or `config.toml` in the
    /// configuration directory.
    pub(crate) fn path(env: &impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
        let named = env(ENV_FILE).filter(|path| !path.is_empty());
        let usual = || dirs::config().map(|dir| dir.join("config.toml"));
        named.map(PathBuf::from).or_else(usual)
    }

    /// Loads the settings. All unset if there is no file.
    pub(crate) fn load(env: &impl Fn(&str) -> Option<String>) -> anyhow::Result<Self> {
        Self::path(env).map_or_else(|| Ok(Self::default()), |path| Self::read(&path))
    }

    fn read(path: &Path) -> anyhow::Result<Self> {
        let text = match fs::read_to_string(path) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            text => text.with_context(|| unreadable(path))?,
        };
        let settings: Self = toml::from_str(&text).with_context(|| {
            let path = path.display();
            tr!(
                en: "{path} is not a valid settings file",
                de: "{path} ist keine gültige Einstellungsdatei",
                fr: "{path} n'est pas un fichier de réglages valide",
                it: "{path} non è un file di impostazioni valido",
            )
        })?;
        // Users may edit the file by hand, so validate its values as well.
        let mut checked = Self::default();
        for key in KEYS {
            if let Some(value) = settings.get(key) {
                let set = checked.set(key, &value);
                set.with_context(|| broken(path))?;
            }
        }
        Ok(checked)
    }

    fn write(&self, path: &Path) -> anyhow::Result<()> {
        replace(path, &toml::to_string(self)?)
    }

    /// Returns a setting's value as text, if it's set.
    fn get(&self, key: &str) -> Option<String> {
        let list = |values: &[String]| Some(values.join(",")).filter(|text| !text.is_empty());
        match key {
            "country" => self.country.map(|country| country.code().to_owned()),
            "insurance" => self.insurance.map(|insurance| insurance.name().to_owned()),
            "languages" => list(&self.languages),
            "location" => self.location.clone(),
            "radius" => self.radius.map(|km| km.to_string()),
            "after" => self.after.clone(),
            "before" => self.before.clone(),
            "weekdays" => list(&self.weekdays),
            "sectors" => list(&self.sectors),
            LANG => self.lang.map(|lang| lang.code().to_owned()),
            AGENT_LOGIN => self.agent_login.map(switch),
            AGENT_BOOKING => self.agent_booking.map(switch),
            AGENT_DOCUMENTS => self.agent_documents.map(switch),
            _ => self.output.map(|format| format.name().to_owned()),
        }
    }

    /// Validates a value and sets the setting.
    fn set(&mut self, key: &str, value: &str) -> anyhow::Result<()> {
        let value = value.trim();
        let wrong = || {
            let expected = expected(key);
            invalid(tr!(
                en: "{key} must be {expected}, not {value:?}",
                de: "Ungültiger Wert {value:?} für {key}. Möglich: {expected}",
                fr: "{key} doit être {expected}, et non {value:?}",
                it: "{key} deve essere {expected}, non {value:?}",
            ))
        };
        match key {
            "country" => {
                let country = Country::from_code(value);
                self.country = Some(country.ok_or_else(&wrong)?);
            }
            "insurance" => {
                let insurance = Insurance::from_name(value);
                self.insurance = Some(insurance.ok_or_else(&wrong)?);
            }
            "languages" => {
                let languages = list(value);
                let code = |code: &String| {
                    matches!(code.len(), 2 | 3) && code.chars().all(|c| c.is_ascii_lowercase())
                };
                ensure!(!languages.is_empty() && languages.iter().all(code), wrong());
                self.languages = languages;
            }
            "location" => {
                ensure!(!value.is_empty(), wrong());
                self.location = Some(value.to_owned());
            }
            "radius" => {
                let km = value.trim_end_matches("km").trim_end().parse();
                let km = km.ok().filter(|km| (1..=MAX_RADIUS).contains(km));
                let expected = || wrong();
                self.radius = Some(km.ok_or_else(expected)?);
            }
            "after" | "before" => {
                let time = clock(value).map_err(|_| wrong())?;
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
                self.weekdays = days.ok_or_else(&wrong)?;
            }
            "sectors" => {
                let sectors = list(value);
                let known = |sector: &String| SECTORS.contains(&sector.as_str());
                ensure!(!sectors.is_empty() && sectors.iter().all(known), wrong());
                self.sectors = sectors;
            }
            LANG => {
                let lang = Lang::from_code(value);
                self.lang = Some(lang.ok_or_else(&wrong)?);
            }
            AGENT_LOGIN | AGENT_BOOKING | AGENT_DOCUMENTS => {
                ensure!(matches!(value, "on" | "off"), wrong());
                *self.agents(key) = Some(value == "on");
            }
            _ => {
                let format = Format::from_str(value, true).ok();
                // Most commands have nothing to put into a calendar.
                let format = format.filter(|format| *format != Format::Ics);
                self.output = Some(format.ok_or_else(&wrong)?);
            }
        }
        Ok(())
    }

    fn unset(&mut self, key: &str) {
        match key {
            "country" => self.country = None,
            "insurance" => self.insurance = None,
            "languages" => self.languages.clear(),
            "location" => self.location = None,
            "radius" => self.radius = None,
            "after" => self.after = None,
            "before" => self.before = None,
            "weekdays" => self.weekdays.clear(),
            "sectors" => self.sectors.clear(),
            LANG => self.lang = None,
            AGENT_LOGIN | AGENT_BOOKING | AGENT_DOCUMENTS => *self.agents(key) = None,
            _ => self.output = None,
        }
    }

    /// Returns one of the settings for agents.
    fn agents(&mut self, key: &str) -> &mut Option<bool> {
        match key {
            AGENT_BOOKING => &mut self.agent_booking,
            AGENT_DOCUMENTS => &mut self.agent_documents,
            _ => &mut self.agent_login,
        }
    }

    /// Whether a setting for agents is enabled.
    pub(crate) fn allows(&self, key: &str) -> bool {
        self.get(key).is_some_and(|value| value == "on")
    }

    /// The effective country. `chosen` comes from an option or the
    /// environment.
    pub(crate) fn country(&self, chosen: Option<Country>) -> Country {
        chosen.or(self.country).unwrap_or_default()
    }

    /// Fills in anything the command doesn't specify and returns the names of
    /// the settings used.
    ///
    /// The saved location only applies in the saved country.
    pub(crate) fn search(
        &self,
        given: Given,
        country: Country,
        query: &mut SearchQuery,
    ) -> Result<Vec<&'static str>, Error> {
        let mut used = Vec::new();
        query.location = if let Some(location) = given.location {
            location
        } else {
            let usual = self
                .location
                .clone()
                .filter(|_| country == self.country(None));
            used.push("location");
            usual.ok_or_else(|| {
                Error::InvalidInput(tr!(
                    en: "no location specified: add one to the command or set a default with `doctolib config set location <location>`",
                    de: "Kein Ort angegeben. Ergänzen Sie ihn im Befehl oder legen Sie mit `doctolib config set location <Ort>` einen Standard fest",
                    fr: "aucun lieu indiqué : ajoutez-le à la commande ou définissez-en un par défaut avec `doctolib config set location <lieu>`",
                    it: "nessun luogo indicato: aggiungilo al comando o impostane uno predefinito con `doctolib config set location <luogo>`",
                ))
            })?
        };
        query.languages = given.languages.unwrap_or_else(|| {
            used.push("languages");
            self.languages.clone()
        });
        // 0 overrides the saved radius.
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

    /// The effective insurance: `chosen` by the command, or from the settings,
    /// in which case it's added to `used`. Only Germany has insurance types.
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

    /// The effective hours: `chosen` by the command, or from the settings.
    /// Specifying either time overrides both saved ones.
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

    /// Lists the settings that were applied, so that users understand why
    /// results are filtered. `None` if none were.
    pub(crate) fn note(&self, used: &[&str]) -> Option<String> {
        let set = used
            .iter()
            .filter_map(|key| Some(format!("{key} {}", self.get(key)?)));
        let set = set.collect::<Vec<_>>().join("; ");
        (!set.is_empty()).then(|| {
            tr!(
                en: "from your settings: {set}",
                de: "aus Ihren Einstellungen: {set}",
                fr: "d'après vos réglages : {set}",
                it: "dalle tue impostazioni: {set}",
            )
        })
    }
}

/// Search options from the command. `None` falls back to the settings, an
/// empty list means no filter.
#[derive(Debug, Default)]
pub(crate) struct Given {
    pub(crate) location: Option<String>,
    pub(crate) languages: Option<Vec<String>>,
    pub(crate) radius: Option<u32>,
    pub(crate) sectors: Option<Vec<String>>,
}

/// `doctolib config`.
#[derive(Debug, clap::Subcommand)]
pub(crate) enum ConfigCommand {
    /// Show your settings and where each one comes from (default).
    Show,
    /// Print a single setting. Prints nothing if it isn't set.
    Get {
        #[arg(value_parser = KEYS)]
        key: String,
    },
    /// Change a setting, e.g. `insurance public` or `languages en,tr`.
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
    /// Print the path of the settings file.
    Path,
}

/// Formats an on/off setting.
fn switch(on: bool) -> String {
    if on { "on" } else { "off" }.to_owned()
}

/// Rejects changes that only the user may make. Being at a `terminal` counts
/// as proof.
pub(crate) fn check(command: &ConfigCommand, terminal: bool) -> anyhow::Result<()> {
    if let ConfigCommand::Set { key, .. } = command {
        let own = [AGENT_LOGIN, AGENT_BOOKING, AGENT_DOCUMENTS].contains(&&**key);
        let message = || {
            tr!(
                en: "{key} can only be set by the user in a terminal",
                de: "{key} kann nur der Nutzer selbst in einem Terminal festlegen",
                fr: "seul l'utilisateur peut définir {key}, dans un terminal",
                it: "solo l'utente può impostare {key}, da un terminale",
            )
        };
        ensure!(terminal || !own, invalid(message()));
    }
    Ok(())
}

/// An effective setting.
#[derive(Debug, Serialize)]
struct Shown {
    key: &'static str,
    value: Option<String>,
    /// `environment`, `file` or `default`; `None` if it isn't set.
    source: Option<&'static str>,
}

/// Describes where a setting comes from.
fn origin(source: &str) -> String {
    match source {
        "environment" => tr!(
            en: "environment",
            de: "Umgebungsvariable",
            fr: "variable d'environnement",
            it: "variabile d'ambiente",
        ),
        "file" => tr!(en: "file", de: "Datei", fr: "fichier", it: "file"),
        _ => tr!(en: "default", de: "Standard", fr: "par défaut", it: "predefinito"),
    }
}

/// The effective settings, including those from the environment.
fn shown(settings: &Settings, env: &impl Fn(&str) -> Option<String>) -> Vec<Shown> {
    let setting = |key: &'static str| {
        let variable = match key {
            "country" => "DOCTOLIB_COUNTRY",
            LANG => ENV_LANG,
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
    let path = Settings::path(env).context(tr!(
        en: "the home directory is unknown: set DOCTOLIB_CONFIG",
        de: "Das Home-Verzeichnis ist unbekannt. Setzen Sie DOCTOLIB_CONFIG",
        fr: "le répertoire personnel est inconnu : définissez DOCTOLIB_CONFIG",
        it: "la cartella home è sconosciuta: imposta DOCTOLIB_CONFIG",
    ))?;
    // Print the path even if the file is invalid.
    if let ConfigCommand::Path = command {
        return Ok(writeln!(out, "{}", path.display())?);
    }
    let mut settings = Settings::read(&path)?;
    match command {
        ConfigCommand::Set { key, value } => {
            settings.set(&key, &value)?;
            settings.write(&path)?;
            let value = settings.get(&key).unwrap_or_default();
            let text = tr!(
                en: "{key} set to {value}",
                de: "{key} ist jetzt {value}",
                fr: "{key} vaut maintenant {value}",
                it: "{key} impostato su {value}",
            );
            writeln!(out, "{text}")?;
        }
        ConfigCommand::Unset { key } => {
            settings.unset(&key);
            settings.write(&path)?;
            let text = tr!(
                en: "{key} removed",
                de: "{key} entfernt",
                fr: "{key} supprimé",
                it: "{key} rimosso",
            );
            writeln!(out, "{text}")?;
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
                    let source = source.map(|source| format!("  ({})", origin(source)));
                    let source = source.unwrap_or_default();
                    writeln!(out, "{key:<16} {value}{source}")?;
                }
                let path = path.display();
                let file = tr!(
                    en: "file: {path}",
                    de: "Datei: {path}",
                    fr: "fichier : {path}",
                    it: "file: {path}",
                );
                writeln!(out, "\n{file}")?;
                Ok(())
            })?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs a command with a settings file in `dir` and returns its output.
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
            ("location", " Musterstadt ", "Musterstadt"),
            ("sectors", "contracted_1", "contracted_1"),
            ("radius", "10 km", "10"),
            ("after", "9", "09:00"),
            ("before", "18:30", "18:30"),
            ("weekdays", "Mo, fr", "mon,fri"),
            ("lang", "fr", "fr"),
            ("output", "text", "text"),
            ("output", "yaml", "yaml"),
            ("output", "JSON", "json"),
            ("agent_login", "off", "off"),
            ("agent_login", "on", "on"),
            ("agent_booking", "on", "on"),
            ("agent_documents", "on", "on"),
        ] {
            let done = config(dir.path(), set(key, value)).unwrap();
            assert_eq!(done, format!("{key} set to {stored}\n"));
            let get = ConfigCommand::Get {
                key: key.to_owned(),
            };
            assert_eq!(config(dir.path(), get).unwrap(), format!("{stored}\n"));
        }
        let file = dir.path().join("sub/config.toml");
        let settings = Settings::read(&file).unwrap();
        assert_eq!(
            settings.note(&["location", "languages"]).unwrap(),
            "from your settings: location Musterstadt; languages en,tr"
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
        let key = "location".to_owned();
        assert_eq!(config(dir.path(), ConfigCommand::Get { key }).unwrap(), "");
    }

    #[test]
    fn only_the_user_can_enable_agent_settings() {
        let own = set("agent_login", "on");
        assert!(check(&own, true).is_ok());
        assert!(check(&set("location", "x"), false).is_ok());
        let error = check(&own, false).unwrap_err();
        assert_eq!(output::failure(&error).status, "invalid_input");
    }

    #[test]
    fn rejects_invalid_values() {
        let dir = tempfile::tempdir().unwrap();
        for (key, value) in [
            ("country", "at"),
            ("insurance", "none"),
            ("languages", "english"),
            ("languages", ","),
            ("location", " "),
            ("radius", "0"),
            ("after", "25:00"),
            ("before", "noon"),
            ("weekdays", "mon,x"),
            ("weekdays", ","),
            ("radius", "far"),
            ("sectors", "1"),
            ("lang", "es"),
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
        // Values edited by hand are normalized like those from `config set`.
        fs::write(&file, "languages = ['EN, tr']\nsectors = ['CONTRACTED_1']").unwrap();
        let settings = Settings::read(&file).unwrap();
        assert_eq!(settings.languages, ["en", "tr"]);
        assert_eq!(settings.sectors, ["contracted_1"]);
        // The name of this setting before 1.0.
        fs::write(&file, "place = 'Musterstadt'").unwrap();
        let settings = Settings::read(&file).unwrap();
        assert_eq!(settings.location.as_deref(), Some("Musterstadt"));
        assert!(Settings::read(dir.path()).is_err());
        assert!(Settings::default().write(&file.join("x")).is_err());
    }

    #[test]
    fn filters_by_hours_and_weekdays() {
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
        // Setting one time replaces both, so that they can't contradict each
        // other.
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
    fn applies_settings_only_where_relevant() {
        let settings = Settings {
            country: Some(Country::France),
            insurance: Some(Insurance::Public),
            location: Some("Lyon".to_owned()),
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
        assert_eq!(used, ["location", "languages", "radius", "sectors"]);
        assert_eq!(query.radius, Some(10));
        assert_eq!(query.location, "Lyon");
        assert_eq!(query.languages, ["en"]);
        assert_eq!(query.sectors, ["contracted_1"]);

        // Lyon isn't in Germany.
        let error = settings.search(Given::default(), de, &mut query);
        assert_eq!(error.unwrap_err().status(), "invalid_input");

        // An empty list disables the filter, and Germany has no sectors.
        let given = Given {
            location: Some("Musterstadt".to_owned()),
            languages: Some(Vec::new()),
            radius: Some(0),
            sectors: None,
        };
        let used = settings.search(given, de, &mut query).unwrap();
        assert_eq!(used, [""; 0]);
        assert_eq!(query.location, "Musterstadt");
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
    fn uses_the_default_location() {
        let path = Settings::path(&|_| None).unwrap();
        assert!(path.ends_with("config.toml"));
        assert!(path.display().to_string().contains("doctolib"));
    }
}
