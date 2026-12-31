//! Help and usage errors in the user's language.
//!
//! The English help comes from the doc comments of the options. [`TEXTS`] has
//! the translations. clap can't translate the words it adds by itself, so for
//! other languages, this module replaces them.

mod texts;
mod usage;

use std::io::{self, IsTerminal as _, Write as _};

use clap::builder::PossibleValue;
use clap::{Arg, Command, CommandFactory, FromArgMatches, Parser};
use doctolib_core::{Country, Lang, tr};

use crate::settings::{ENV_LANG, Settings};
use texts::TEXTS;
use usage::{colored, message};

/// A paragraph of the help in all languages, without the final period.
struct Text {
    en: &'static str,
    de: &'static str,
    fr: &'static str,
    it: &'static str,
}

/// The arguments as text. Paths don't have to be valid UTF-8.
pub(crate) fn arguments() -> impl Iterator<Item = String> {
    let args = std::env::args_os().skip(1);
    args.map(|arg| arg.to_string_lossy().into_owned())
}

/// The value of an option, before the options are parsed.
fn option(args: &[String], name: &str) -> Option<String> {
    let pairs = args.iter().zip(args.iter().skip(1));
    let mut separate = pairs.filter(|(arg, _)| *arg == name);
    let joined = |arg: &String| Some(arg.strip_prefix(name)?.strip_prefix('=')?.to_owned());
    let value = separate.next().map(|(_, value)| value.clone());
    value.or_else(|| args.iter().find_map(joined))
}

fn settings(args: &[String], env: &impl Fn(&str) -> Option<String>) -> Settings {
    if args.iter().any(|arg| arg == "--no-config") {
        return Settings::default();
    }
    Settings::load(env).unwrap_or_default()
}

/// The country that the arguments select.
fn chosen_country(
    args: &[String],
    env: &impl Fn(&str) -> Option<String>,
    settings: &Settings,
) -> Country {
    let country = option(args, "--country").or_else(|| env("DOCTOLIB_COUNTRY"));
    let country = country.and_then(|code| Country::from_code(&code));
    let own = args.iter().find_map(|arg| Country::of_url(arg));
    settings.country(own.or(country))
}

/// The country to use in the help, which is created before the options are
/// parsed.
pub(crate) fn country(env: &impl Fn(&str) -> Option<String>) -> Country {
    let args: Vec<String> = arguments().collect();
    chosen_country(&args, env, &settings(&args, env))
}

/// Finds out which language to use before the options are parsed, because
/// parsing them may already print something.
pub(crate) fn language(
    args: impl Iterator<Item = String>,
    env: &impl Fn(&str) -> Option<String>,
) -> Lang {
    let args: Vec<String> = args.take_while(|arg| arg != "--").collect();
    let settings = settings(&args, env);
    let lang = option(&args, "--lang").or_else(|| env(ENV_LANG));
    let lang = lang.and_then(|code| Lang::from_code(&code));
    if let Some(lang) = lang.or(settings.lang) {
        return lang;
    }
    chosen_country(&args, env, &settings).into()
}

/// Translates a help text paragraph by paragraph.
fn translated(text: &str) -> String {
    let paragraphs = text.split("\n\n").map(|english| {
        let start = english.strip_suffix('.').unwrap_or(english);
        let Some(text) = TEXTS.iter().find(|text| text.en == start) else {
            return english.to_owned();
        };
        let all = [text.en, text.de, text.fr, text.it];
        let found = Lang::current().choose(all.map(str::to_owned));
        format!("{found}{}", &english[start.len()..])
    });
    paragraphs.collect::<Vec<_>>().join("\n\n")
}

/// Translates the help of a command, its options and its subcommands.
pub(crate) fn texts(mut command: Command) -> Command {
    if Lang::current() == Lang::En {
        return command;
    }
    if let Some(about) = command.get_about().map(ToString::to_string) {
        command = command.about(translated(&about));
    }
    if let Some(about) = command.get_long_about().map(ToString::to_string) {
        command = command.long_about(translated(&about));
    }
    let command = command.mut_args(|mut arg| {
        if let Some(help) = arg.get_help().map(ToString::to_string) {
            arg = arg.help(translated(&help));
        }
        if let Some(help) = arg.get_long_help().map(ToString::to_string) {
            arg = arg.long_help(translated(&help));
        }
        arg
    });
    command.mut_subcommands(texts)
}

/// Lists an option's possible values. One per line if they are explained.
fn values(arg: &Arg, long: bool) -> Option<String> {
    let mut all = Vec::new();
    if arg.get_action().takes_values() {
        all = arg.get_possible_values();
    }
    let explained = |value: &PossibleValue| {
        let help = value.get_help().map(ToString::to_string);
        let help = help.map(|help| format!(": {}", translated(&help)));
        format!("\n- {}{}", value.get_name(), help.unwrap_or_default())
    };
    if all.is_empty() {
        return None;
    }
    let title = tr!(en: "possible values:", de: "mögliche Werte:", fr: "valeurs possibles :", it: "valori possibili:");
    if long && all.iter().any(|value| value.get_help().is_some()) {
        let list: String = all.iter().map(explained).collect();
        return Some(format!("{title}{list}"));
    }
    let names: Vec<&str> = all.iter().map(PossibleValue::get_name).collect();
    Some(format!("[{title} {}]", names.join(", ")))
}

/// Adds the environment variable, default and possible values to an option's
/// help. clap would do so in English.
fn details(arg: Arg) -> Arg {
    let mut hints = Vec::new();
    if let Some(name) = arg.get_env().map(|name| name.to_string_lossy()) {
        let value = std::env::var(&*name).unwrap_or_default();
        let value = if arg.is_hide_env_values_set() {
            String::new()
        } else {
            format!("={value}")
        };
        hints.push(tr!(en: "[env: {name}{value}]", de: "[Umgebungsvariable: {name}{value}]", fr: "[variable d'environnement : {name}{value}]", it: "[variabile d'ambiente: {name}{value}]"));
    }
    let usual = arg.get_default_values().iter();
    let usual: Vec<_> = usual.map(|value| value.to_string_lossy()).collect();
    let shown = arg.get_action().takes_values() && !arg.is_hide_default_value_set();
    if shown && !usual.is_empty() {
        let usual = usual.join(" ");
        hints.push(tr!(en: "[default: {usual}]", de: "[Standard: {usual}]", fr: "[par défaut : {usual}]", it: "[predefinito: {usual}]"));
    }
    let with = |help: String, gap: &str, line: &str, long: bool| {
        let hints = hints.iter().cloned().chain(values(&arg, long));
        let hints = hints.collect::<Vec<_>>().join(line);
        let gap = if help.is_empty() || hints.is_empty() {
            ""
        } else {
            gap
        };
        format!("{help}{gap}{hints}")
    };
    let short = arg.get_help().map_or_default(ToString::to_string);
    let long = arg.get_long_help().map(ToString::to_string);
    let long = with(long.unwrap_or_else(|| short.clone()), "\n\n", "\n", true);
    let short = with(short, " ", " ", false);
    arg.help(short)
        .long_help(long)
        .hide_env(true)
        .hide_default_value(true)
        .hide_possible_values(true)
}

/// Replaces everything clap would print in English.
fn localized(mut command: Command) -> Command {
    // Adds clap's own options and commands, so that they are translated too.
    command.build();
    with_details(texts(command))
}

fn with_details(command: Command) -> Command {
    command.mut_args(details).mut_subcommands(with_details)
}

/// Parses the options in the current language.
fn read<T: CommandFactory + FromArgMatches>(
    args: Vec<std::ffi::OsString>,
) -> Result<T, clap::Error> {
    let mut command = localized(T::command());
    let mut matches = command.try_get_matches_from_mut(args)?;
    T::from_arg_matches_mut(&mut matches).map_err(|error| error.format(&mut command))
}

/// Parses the options. Prints the help or an error and exits if necessary.
pub(crate) fn parse<T: Parser>() -> T {
    if Lang::current() == Lang::En {
        return T::parse();
    }
    let error = match read(std::env::args_os().collect()) {
        Ok(options) => return options,
        Err(error) => error,
    };
    if error.use_stderr() {
        let color = colored(io::stderr().is_terminal(), &crate::env);
        let _ = write!(io::stderr(), "{}", message(&error, color));
    } else {
        let color = colored(io::stdout().is_terminal(), &crate::env);
        let _ = write!(io::stdout(), "{}", message(&error, color));
    }
    std::process::exit(error.exit_code());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Cli;

    /// All English paragraphs of a command's help.
    fn paragraphs(command: &Command, all: &mut Vec<String>) {
        let mut add = |text: Option<&clap::builder::StyledStr>| {
            for part in text
                .map(ToString::to_string)
                .iter()
                .flat_map(|text| text.split("\n\n"))
            {
                all.push(part.strip_suffix('.').unwrap_or(part).to_owned());
            }
        };
        add(command.get_about());
        add(command.get_long_about());
        for arg in command.get_arguments() {
            add(arg.get_help());
            add(arg.get_long_help());
            for value in arg.get_possible_values() {
                add(value.get_help());
            }
        }
        for command in command.get_subcommands() {
            paragraphs(command, all);
        }
    }

    #[test]
    fn has_help_for_everything_in_all_languages() {
        let mut command = Cli::command();
        command.build();
        let mut all = Vec::new();
        paragraphs(&command, &mut all);
        let known = |english: &&String| !TEXTS.iter().any(|text| text.en == **english);
        let mut missing: Vec<_> = all.iter().filter(known).collect();
        missing.sort();
        missing.dedup();
        assert!(
            missing.is_empty(),
            "translate these in help/texts.rs: {missing:#?}"
        );
        for text in &TEXTS {
            assert!(all.iter().any(|one| one == text.en), "unused: {}", text.en);
            // Options and values must be the same in all languages.
            for other in [text.de, text.fr, text.it] {
                assert!(!other.is_empty() && !other.ends_with('.'), "{other}");
                let code = |text: &str| {
                    let parts = text.split('`').skip(1).step_by(2);
                    let mut parts: Vec<_> = parts.map(str::to_owned).collect();
                    parts.sort();
                    parts
                };
                assert_eq!(code(other), code(text.en), "{other}");
            }
        }
    }

    #[test]
    fn keeps_texts_it_does_not_know() {
        let command = Command::new("x").subcommand(Command::new("y").about("Something else."));
        let command = Lang::De.within(|| texts(command));
        assert!(command.get_about().is_none());
        let about = command.find_subcommand("y").unwrap().get_about();
        assert_eq!(about.unwrap().to_string(), "Something else.");
    }

    /// The language for a command line and one environment variable.
    fn chosen(args: &str, variable: (&str, &str)) -> Lang {
        let env = |name: &str| (name == variable.0).then(|| variable.1.to_owned());
        language(args.split(' ').map(str::to_owned), &env)
    }

    #[test]
    fn chooses_the_language() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config.toml");
        let path = file.to_str().unwrap();
        let settings = |text: &str| std::fs::write(&file, text).unwrap();
        let here = |args: &str| chosen(args, ("DOCTOLIB_CONFIG", path));

        // By default, it's the language of the site.
        settings("");
        assert_eq!(here("search x"), Lang::De);
        assert_eq!(here("--country fr search x"), Lang::Fr);
        assert_eq!(here("search x --country=it"), Lang::It);
        assert_eq!(
            here("--country fr profile https://www.doctolib.it/x"),
            Lang::It
        );
        settings("country = 'fr'");
        assert_eq!(here("search x"), Lang::Fr);
        assert_eq!(here("search x --no-config"), Lang::De);
        assert_eq!(here("search x -- --country it"), Lang::Fr);
        // The setting comes before that, and the option before the setting.
        settings("country = 'fr'\nlang = 'en'");
        assert_eq!(here("profile https://www.doctolib.it/x"), Lang::En);
        assert_eq!(here("--lang it search x"), Lang::It);
        assert_eq!(here("search x --lang=de"), Lang::De);
        // clap rejects this later, so it doesn't matter much.
        assert_eq!(here("search x --lang es"), Lang::En);

        let none = "--no-config search x";
        assert_eq!(chosen(none, ("DOCTOLIB_LANG", "it")), Lang::It);
        assert_eq!(chosen(none, ("DOCTOLIB_COUNTRY", "fr")), Lang::Fr);
        let both = "--no-config --lang de search x";
        assert_eq!(chosen(both, ("DOCTOLIB_LANG", "it")), Lang::De);
    }

    /// What `doctolib` prints instead of running a command.
    fn printed(lang: Lang, args: &str) -> String {
        let args = ["doctolib"].into_iter().chain(args.split(' '));
        let args = args.map(Into::into).collect();
        lang.within(|| message(&read::<Cli>(args).unwrap_err(), false))
    }

    #[test]
    fn prints_the_help_in_all_languages() {
        for (lang, words) in [
            (
                Lang::De,
                [
                    "Behandler und Praxen suchen.\n",
                    "\nAufruf: doctolib search [OPTIONS] <SPECIALTY>",
                    "\nArgumente:\n",
                    "\nOptionen:\n",
                    "[Umgebungsvariable: DOCTOLIB_COUNTRY=",
                    "[mögliche Werte: female, male]",
                    "[Standard: 1]",
                    "- ics: iCalendar, nur für `appointments` und `book`\n",
                    "Hilfe anzeigen (kurz mit '-h')",
                ],
            ),
            (
                Lang::Fr,
                [
                    "Rechercher des praticiens et des cabinets.\n",
                    "\nUtilisation : doctolib search [OPTIONS] <SPECIALTY>",
                    "\nArguments :\n",
                    "\nOptions :\n",
                    "[variable d'environnement : DOCTOLIB_COUNTRY=",
                    "[valeurs possibles : female, male]",
                    "[par défaut : 1]",
                    "- ics: iCalendar, uniquement pour `appointments` et `book`\n",
                    "Afficher l'aide (résumé avec '-h')",
                ],
            ),
            (
                Lang::It,
                [
                    "Cerca professionisti e studi.\n",
                    "\nUso: doctolib search [OPTIONS] <SPECIALTY>",
                    "\nArgomenti:\n",
                    "\nOpzioni:\n",
                    "[variabile d'ambiente: DOCTOLIB_COUNTRY=",
                    "[valori possibili: female, male]",
                    "[predefinito: 1]",
                    "- ics: iCalendar, solo per `appointments` e `book`\n",
                    "Mostra la guida (riepilogo con '-h')",
                ],
            ),
        ] {
            let help = printed(lang, "search --help");
            for word in words {
                assert!(help.contains(word), "{word}\n{help}");
            }
            assert_eq!(printed(lang, "help search"), help);
            for english in ["Usage", "possible values", "[default", "Print"] {
                assert!(!help.contains(english), "{help}");
            }
            // The variable's value may be private, e.g. in `$SHELL`.
            let help = printed(lang, "completion -h");
            assert!(help.contains("SHELL]"), "{help}");
        }
        let help = printed(Lang::De, "--help");
        assert!(help.contains("\nBefehle:\n  lookup "), "{help}");
    }

    #[test]
    fn explains_usage_errors_in_all_languages() {
        for (args, de, fr, it) in [
            (
                "lookup x --refresh",
                "Unbekanntes Argument '--refresh'\n",
                "argument '--refresh' inconnu\n",
                "argomento '--refresh' sconosciuto\n",
            ),
            (
                "serch",
                "Unbekannter Befehl 'serch'\n\n  Meinten Sie 'search'?\n",
                "commande 'serch' inconnue\n\n  vouliez-vous dire 'search' ?\n",
                "comando 'serch' sconosciuto\n\n  intendevi 'search'?\n",
            ),
            (
                "lookup",
                "Es fehlen Angaben:\n  <TEXT>\n\nAufruf: doctolib lookup <TEXT>\n",
                "il manque des arguments obligatoires :\n  <TEXT>\n\nUtilisation : doctolib lookup <TEXT>\n",
                "mancano argomenti obbligatori:\n  <TEXT>\n\nUso: doctolib lookup <TEXT>\n",
            ),
            (
                "watch check x",
                "Ungültiger Wert 'x' für '[ID]': Erwartet wird eine gültige Zahl\n",
                "valeur 'x' incorrecte pour '[ID]' : un nombre valide est attendu\n",
                "valore 'x' non valido per '[ID]': è previsto un numero valido\n",
            ),
            (
                "watch check 5000000000",
                "Ungültiger Wert '5000000000' für '[ID]': Erwartet wird eine gültige Zahl\n",
                "valeur '5000000000' incorrecte pour '[ID]' : un nombre valide est attendu\n",
                "valore '5000000000' non valido per '[ID]': è previsto un numero valido\n",
            ),
            (
                "slots x --from soon",
                "Ungültiger Wert 'soon' für '--from <FROM>': Erwartet wird ein Datum wie 31.01.2027\n",
                "valeur 'soon' incorrecte pour '--from <FROM>' : une date comme 31/01/2027 est attendue\n",
                "valore 'soon' non valido per '--from <FROM>': è prevista una data come 31/01/2027\n",
            ),
            (
                "search x --gender y",
                "Ungültiger Wert 'y' für '--gender <GENDER>'\n  [mögliche Werte: female, male]\n",
                "valeur 'y' incorrecte pour '--gender <GENDER>'\n  [valeurs possibles : female, male]\n",
                "valore 'y' non valido per '--gender <GENDER>'\n  [valori possibili: female, male]\n",
            ),
            (
                "search x --page",
                "Für '--page <PAGE>' fehlt ein Wert\n",
                "il manque une valeur pour '--page <PAGE>'\n",
                "manca un valore per '--page <PAGE>'\n",
            ),
            (
                "search x --page 1 --page 2",
                "'--page <PAGE>' ist nur einmal möglich\n",
                "'--page <PAGE>' ne peut être utilisé qu'une fois\n",
                "'--page <PAGE>' può essere usato una sola volta\n",
            ),
            (
                "login --agent --code 1",
                "'--agent' lässt sich nicht mit '--code <CODE>' kombinieren\n",
                "'--agent' ne peut pas être combiné avec '--code <CODE>'\n",
                "'--agent' non può essere usato insieme a '--code <CODE>'\n",
            ),
        ] {
            for (lang, prefix, expected, more) in [
                (Lang::De, "Fehler: ", de, "erhalten Sie mit '--help'."),
                (Lang::Fr, "erreur : ", fr, "utilisez '--help'."),
                (Lang::It, "errore: ", it, "usa '--help'."),
            ] {
                let text = printed(lang, args);
                let text = text.strip_prefix(prefix).unwrap();
                assert!(text.starts_with(expected), "{text}");
                assert!(text.ends_with(&format!("{more}\n")), "{text}");
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn falls_back_to_the_original_message() {
        use std::os::unix::ffi::OsStringExt as _;

        let args = vec![
            "doctolib".into(),
            "lookup".into(),
            std::ffi::OsString::from_vec(vec![255]),
        ];
        let text = Lang::De.within(|| message(&read::<Cli>(args).unwrap_err(), false));
        assert!(text.starts_with("error: invalid UTF-8"), "{text}");
    }

    #[test]
    fn uses_colors_only_in_a_terminal() {
        let env = |name: &str| (name == "TERM").then(|| "xterm".to_owned());
        assert_eq!(colored(true, &env), !cfg!(windows));
        assert!(!colored(false, &env));
        assert!(!colored(true, &|_| None));
        assert!(!colored(true, &|_| Some("1".to_owned())));
        assert!(!colored(true, &|_| Some("dumb".to_owned())));
        let error =
            Lang::De.within(|| read::<Cli>(vec!["doctolib".into(), "x".into()]).unwrap_err());
        let text = Lang::De.within(|| message(&error, true));
        assert!(
            text.starts_with("\u{1b}[1;31mFehler:\u{1b}[0m Unbekannter Befehl"),
            "{text}"
        );
    }
}
