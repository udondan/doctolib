//! Language codes.
//!
//! Doctolib uses country codes for some languages, such as `gb` for English,
//! and finds nothing for the standard code. The client uses ISO 639-1 codes
//! and translates them.

/// ISO code and Doctolib's code, where they differ.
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

/// Converts an ISO code to Doctolib's.
pub(crate) fn to_doctolib(code: &str) -> String {
    let code = code.trim().to_lowercase();
    let known = CODES.iter().find(|(usual, _)| *usual == code);
    known.map_or(code, |(_, theirs)| (*theirs).to_owned())
}

/// Converts a Doctolib code to ISO.
pub(crate) fn from_doctolib(code: String) -> String {
    let known = CODES.iter().find(|(_, theirs)| *theirs == code);
    known.map_or(code, |(usual, _)| (*usual).to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translates_differing_codes() {
        assert_eq!(to_doctolib(" EN "), "gb");
        assert_eq!(to_doctolib("tr"), "tr");
        assert_eq!(from_doctolib("gb".to_owned()), "en");
        assert_eq!(from_doctolib("tr".to_owned()), "tr");
    }
}
