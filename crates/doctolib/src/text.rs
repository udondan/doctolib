//! The results as text for a terminal.

use std::io::Write;

use doctolib_core::model::{ErrorBody, Keywords};

/// `text` without control characters, so that a text from Doctolib cannot
/// move the cursor or change the terminal.
fn clean(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).collect()
}

pub(crate) fn error(body: &ErrorBody, out: &mut impl Write) -> anyhow::Result<()> {
    writeln!(out, "error: {}", clean(&body.error))?;
    Ok(())
}

pub(crate) fn keywords(result: &Keywords, out: &mut impl Write) -> anyhow::Result<()> {
    if result.keywords.is_empty() && result.profiles.is_empty() {
        writeln!(out, "nothing found")?;
    }
    for keyword in &result.keywords {
        writeln!(out, "{}  {}", clean(&keyword.slug), clean(&keyword.name))?;
    }
    for profile in &result.profiles {
        let details = [
            Some(&profile.name),
            profile.kind.as_ref(),
            profile.city.as_ref(),
        ];
        let details: Vec<String> = details.into_iter().flatten().map(|d| clean(d)).collect();
        writeln!(out, "\n{}", details.join(", "))?;
        if let Some(url) = &profile.url {
            writeln!(out, "  {url}")?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use doctolib_core::model::{Keyword, Profile};

    use super::*;

    #[test]
    fn prints_keywords_without_control_characters() {
        let result = Keywords {
            keywords: vec![Keyword {
                slug: "zahnmedizin".into(),
                name: "Zahn\u{1b}[31marzt".into(),
            }],
            profiles: vec![
                Profile {
                    name: "Dr. Erika Muster".into(),
                    kind: Some("Zahnärztin".into()),
                    city: Some("Musterstadt".into()),
                    url: Some("https://www.doctolib.de/x".into()),
                },
                Profile {
                    name: "Praxis Beispiel".into(),
                    kind: None,
                    city: None,
                    url: None,
                },
            ],
        };
        let mut out = Vec::new();
        keywords(&result, &mut out).unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "zahnmedizin  Zahn[31marzt\n\
             \nDr. Erika Muster, Zahnärztin, Musterstadt\n  https://www.doctolib.de/x\n\
             \nPraxis Beispiel\n"
        );
    }

    #[test]
    fn says_that_nothing_was_found() {
        let result = Keywords {
            keywords: Vec::new(),
            profiles: Vec::new(),
        };
        let mut out = Vec::new();
        keywords(&result, &mut out).unwrap();
        assert_eq!(out, b"nothing found\n");
    }
}
