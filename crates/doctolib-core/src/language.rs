//! The codes of languages.
//!
//! Doctolib names some languages by a country, like `gb` for English, and
//! finds nothing for the usual code. The client uses the usual codes (ISO
//! 639-1) and translates them.

/// The usual code, and the one of Doctolib where it differs.
const CODES: [(&str, &str); 16] = [
    ("az", "aze"),
    ("cs", "cz"),
    ("da", "dk"),
    ("el", "gr"),
    ("en", "gb"),
    ("he", "il"),
    ("ja", "jp"),
    ("ko", "kr"),
    ("lo", "la"),
    ("ps", "pus"),
    ("sr", "rs"),
    ("sv", "se"),
    ("uk", "ua"),
    ("vi", "vn"),
    ("wo", "wol"),
    ("zh", "cn"),
];

/// The code of Doctolib for a usual one.
pub(crate) fn to_doctolib(code: &str) -> String {
    let code = code.trim().to_lowercase();
    let known = CODES.iter().find(|(usual, _)| *usual == code);
    known.map_or(code, |(_, theirs)| (*theirs).to_owned())
}

/// The usual code for one of Doctolib.
pub(crate) fn from_doctolib(code: String) -> String {
    let known = CODES.iter().find(|(_, theirs)| *theirs == code);
    known.map_or(code, |(usual, _)| (*usual).to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translates_the_codes_that_differ() {
        assert_eq!(to_doctolib(" EN "), "gb");
        assert_eq!(to_doctolib("tr"), "tr");
        assert_eq!(from_doctolib("gb".to_owned()), "en");
        assert_eq!(from_doctolib("tr".to_owned()), "tr");
    }
}
