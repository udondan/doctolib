//! How commands print their results: as text, JSON or YAML.
//!
//! JSON and YAML quote the strings from Doctolib, so that they cannot change
//! the structure of the document.

use std::io::Write;

use doctolib_core::model::ErrorBody;
use serde::{Deserialize, Serialize};

/// How to print the result.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Format {
    Text,
    Json,
    Yaml,
}

impl Format {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Json => "json",
            Self::Yaml => "yaml",
        }
    }

    /// Text for a terminal, else JSON.
    pub(crate) fn for_terminal(terminal: bool) -> Self {
        if terminal { Self::Text } else { Self::Json }
    }
}

/// Prints `value` as JSON or YAML, or as text with `text`.
pub(crate) fn show<T: Serialize, W: Write>(
    value: &T,
    format: Format,
    out: &mut W,
    text: impl FnOnce(&T, &mut W) -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    match format {
        Format::Text => text(value, out)?,
        Format::Json => {
            serde_json::to_writer_pretty(&mut *out, value)?;
            writeln!(out)?;
        }
        Format::Yaml => serde_saphyr::to_io_writer(out, value)?,
    }
    Ok(())
}

/// An error for machines: its message and a stable status like `blocked`.
pub(crate) fn failure(error: &anyhow::Error) -> ErrorBody {
    match error.downcast_ref::<doctolib_core::Error>() {
        Some(core) => core.body(),
        None => ErrorBody {
            error: format!("{error:#}"),
            status: "error".to_owned(),
            retry_after: None,
            candidates: Vec::new(),
        },
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn print(value: &Value, format: Format) -> String {
        let mut out = Vec::new();
        show(value, format, &mut out, |v, out| Ok(writeln!(out, "{v}")?)).unwrap();
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn prints_text_only_to_terminals() {
        assert_eq!(Format::for_terminal(true), Format::Text);
        assert_eq!(Format::for_terminal(false), Format::Json);
    }

    #[test]
    fn prints_the_formats() {
        let value = json!({ "slug": "zahnmedizin" });
        assert_eq!(print(&value, Format::Text), "{\"slug\":\"zahnmedizin\"}\n");
        assert_eq!(
            print(&value, Format::Json),
            "{\n  \"slug\": \"zahnmedizin\"\n}\n"
        );
        assert_eq!(print(&value, Format::Yaml), "slug: zahnmedizin\n");
    }

    #[test]
    fn quotes_strings_in_yaml() {
        for name in [
            "a: b",
            "line\nbreak",
            "# x",
            "- x",
            "&x",
            "!x",
            "---",
            "null",
            "no",
        ] {
            let value = json!([{ "name": name }]);
            let back: Value = serde_saphyr::from_str(&print(&value, Format::Yaml)).unwrap();
            assert_eq!(back, value, "{name:?}");
        }
    }

    #[test]
    fn describes_errors_for_machines() {
        let body = failure(&anyhow::anyhow!("denied").context("cannot write"));
        assert_eq!(
            (&*body.status, &*body.error),
            ("error", "cannot write: denied")
        );
        let body = failure(&doctolib_core::Error::Timeout("Doctolib").into());
        assert_eq!(body.status, "timeout");
    }
}
