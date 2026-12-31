//! Formats clap's help and usage errors.

use std::fmt::Write as _;
use std::num::ParseIntError;

use clap::error::{ContextKind, ContextValue, ErrorKind};
use doctolib_core::tr;

/// Translates clap's headings.
fn headings(help: &str) -> String {
    let words = [
        (
            "Usage:",
            tr!(en: "Usage:", de: "Aufruf:", fr: "Utilisation :", it: "Uso:"),
        ),
        (
            "Commands:",
            tr!(en: "Commands:", de: "Befehle:", fr: "Commandes :", it: "Comandi:"),
        ),
        (
            "Arguments:",
            tr!(en: "Arguments:", de: "Argumente:", fr: "Arguments :", it: "Argomenti:"),
        ),
        (
            "Options:",
            tr!(en: "Options:", de: "Optionen:", fr: "Options :", it: "Opzioni:"),
        ),
    ];
    let replace = |help: String, (from, to): (&str, String)| help.replacen(from, &to, 1);
    words.into_iter().fold(help.to_owned(), replace)
}

/// The strings that clap attached to an error.
fn context(error: &clap::Error, kind: ContextKind) -> Vec<String> {
    match error.get(kind) {
        Some(ContextValue::String(text)) => vec![text.clone()],
        Some(ContextValue::Strings(texts)) => texts.clone(),
        _ => Vec::new(),
    }
}

/// What's wrong with the arguments. `None` if clap reports something that
/// `doctolib` has no translation for.
fn problem(error: &clap::Error) -> Option<String> {
    let list = |kind| context(error, kind);
    let first = |kind| list(kind).into_iter().next();
    let arg = first(ContextKind::InvalidArg).unwrap_or_default();
    let value = first(ContextKind::InvalidValue).unwrap_or_default();
    Some(match error.kind() {
        ErrorKind::ArgumentConflict => {
            let other = list(ContextKind::PriorArg).join("', '");
            if other.is_empty() || other == arg {
                tr!(
                    en: "the argument '{arg}' cannot be used multiple times",
                    de: "'{arg}' ist nur einmal möglich",
                    fr: "'{arg}' ne peut être utilisé qu'une fois",
                    it: "'{arg}' può essere usato una sola volta",
                )
            } else {
                tr!(
                    en: "the argument '{arg}' cannot be used with '{other}'",
                    de: "'{arg}' lässt sich nicht mit '{other}' kombinieren",
                    fr: "'{arg}' ne peut pas être combiné avec '{other}'",
                    it: "'{arg}' non può essere usato insieme a '{other}'",
                )
            }
        }
        ErrorKind::InvalidValue if value.is_empty() => tr!(
            en: "a value is required for '{arg}' but none was supplied",
            de: "Für '{arg}' fehlt ein Wert",
            fr: "il manque une valeur pour '{arg}'",
            it: "manca un valore per '{arg}'",
        ),
        ErrorKind::InvalidValue => {
            let all = list(ContextKind::ValidValue).join(", ");
            tr!(
                en: "invalid value '{value}' for '{arg}'\n  [possible values: {all}]",
                de: "Ungültiger Wert '{value}' für '{arg}'\n  [mögliche Werte: {all}]",
                fr: "valeur '{value}' incorrecte pour '{arg}'\n  [valeurs possibles : {all}]",
                it: "valore '{value}' non valido per '{arg}'\n  [valori possibili: {all}]",
            )
        }
        ErrorKind::ValueValidation => {
            let why = std::error::Error::source(error)?;
            // clap describes numbers outside the range in English.
            let number = why.is::<ParseIntError>() || why.to_string().contains(" is not in ");
            let why = if number {
                tr!(
                    en: "expected a valid number",
                    de: "Erwartet wird eine gültige Zahl",
                    fr: "un nombre valide est attendu",
                    it: "è previsto un numero valido",
                )
            } else {
                why.to_string()
            };
            tr!(
                en: "invalid value '{value}' for '{arg}': {why}",
                de: "Ungültiger Wert '{value}' für '{arg}': {why}",
                fr: "valeur '{value}' incorrecte pour '{arg}' : {why}",
                it: "valore '{value}' non valido per '{arg}': {why}",
            )
        }
        ErrorKind::UnknownArgument => tr!(
            en: "unexpected argument '{arg}' found",
            de: "Unbekanntes Argument '{arg}'",
            fr: "argument '{arg}' inconnu",
            it: "argomento '{arg}' sconosciuto",
        ),
        ErrorKind::InvalidSubcommand => {
            let name = first(ContextKind::InvalidSubcommand).unwrap_or_default();
            tr!(
                en: "unrecognized subcommand '{name}'",
                de: "Unbekannter Befehl '{name}'",
                fr: "commande '{name}' inconnue",
                it: "comando '{name}' sconosciuto",
            )
        }
        ErrorKind::MissingRequiredArgument => {
            let all = list(ContextKind::InvalidArg).join("\n  ");
            tr!(
                en: "the following required arguments were not provided:\n  {all}",
                de: "Es fehlen Angaben:\n  {all}",
                fr: "il manque des arguments obligatoires :\n  {all}",
                it: "mancano argomenti obbligatori:\n  {all}",
            )
        }
        _ => return None,
    })
}

/// Formats clap's help or a usage error.
pub(super) fn message(error: &clap::Error, color: bool) -> String {
    let printed = error.render();
    let printed = if color {
        printed.ansi().to_string()
    } else {
        printed.to_string()
    };
    if !error.use_stderr() || error.kind() == ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand {
        return headings(&printed);
    }
    let Some(problem) = problem(error) else {
        return printed;
    };
    let (bold, end) = if color {
        ("\u{1b}[1;31m", "\u{1b}[0m")
    } else {
        ("", "")
    };
    let mut text = tr!(
        en: "{bold}error:{end} {problem}\n",
        de: "{bold}Fehler:{end} {problem}\n",
        fr: "{bold}erreur :{end} {problem}\n",
        it: "{bold}errore:{end} {problem}\n",
    );
    let similar = [
        ContextKind::SuggestedArg,
        ContextKind::SuggestedSubcommand,
        ContextKind::SuggestedValue,
    ];
    let similar = similar.into_iter().flat_map(|kind| context(error, kind));
    let similar = similar.collect::<Vec<_>>().join("', '");
    if !similar.is_empty() {
        let hint = tr!(
            en: "similar: '{similar}'",
            de: "Meinten Sie '{similar}'?",
            fr: "vouliez-vous dire '{similar}' ?",
            it: "intendevi '{similar}'?",
        );
        let _ = write!(text, "\n  {hint}\n");
    }
    if let Some(ContextValue::StyledStr(usage)) = error.get(ContextKind::Usage) {
        let _ = write!(text, "\n{}\n", headings(&usage.to_string()));
    }
    let more = tr!(
        en: "For more information, try '--help'.",
        de: "Weitere Informationen erhalten Sie mit '--help'.",
        fr: "Pour en savoir plus, utilisez '--help'.",
        it: "Per maggiori informazioni, usa '--help'.",
    );
    let _ = write!(text, "\n{more}\n");
    text
}

/// Whether to use colors, by the same rules as clap. Older Windows consoles
/// would print the escape codes.
pub(super) fn colored(terminal: bool, env: &impl Fn(&str) -> Option<String>) -> bool {
    let set = |name: &str| env(name).is_some_and(|value| !value.is_empty());
    let dumb = env("TERM").is_none_or(|term| term == "dumb");
    terminal && !set("NO_COLOR") && !dumb && !cfg!(windows)
}
