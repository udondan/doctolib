//! The information Doctolib and the practice ask for when booking.

use jiff::Unit;
use jiff::civil::Date;
use serde_json::{Value, json};

use crate::model::Address;
use crate::{Country, Error, tr};

/// Whether a value is missing, empty or `null`.
pub(super) fn blank(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(text) => text.is_empty(),
        Value::Array(list) => list.iter().all(blank),
        Value::Object(map) => map.values().all(blank),
        _ => false,
    }
}

/// Plain text of a notice, which may contain HTML.
fn plain(html: &str) -> String {
    let mut parts = html.split('<');
    let mut text = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        text.push(' ');
        text.push_str(part.split_once('>').map_or("", |(_, text)| text));
    }
    let text = text.replace("&nbsp;", " ").replace("&amp;", "&");
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The patient details a practice asks for.
pub(super) struct Patient {
    /// Whether the patient has been there before.
    pub known: bool,
    pub born: Option<Date>,
    /// The address, for practices that require one.
    pub address: Option<Address>,
}

/// Checks an age rule, which names the ages that are refused, e.g. `gt` 17
/// `year`. Returns true only if the patient can definitely book.
fn age_allowed(rule: &Value, born: Option<Date>, today: Date) -> bool {
    let unit = match rule["unit"].as_str().map(|unit| unit.trim_end_matches('s')) {
        Some("year") => Unit::Year,
        Some("month") => Unit::Month,
        _ => return false,
    };
    let age = born.and_then(|born| born.until((unit, today)).ok());
    let (Some(age), Some(limit)) = (age, rule["age"].as_i64()) else {
        return false;
    };
    let age = match unit {
        Unit::Year => i64::from(age.get_years()),
        _ => i64::from(age.get_months()),
    };
    match rule["operator"].as_str() {
        Some("gt") => age < limit,
        Some("lt") => age > limit,
        _ => false,
    }
}

/// The practice's notices for an appointment. Fails if one of them rules out
/// the booking or asks a question.
pub(super) fn notices(
    rules: &Value,
    patient: &Patient,
    today: Date,
) -> Result<Vec<String>, String> {
    let mut notices = Vec::new();
    for rule in rules.as_array().into_iter().flatten() {
        let body = plain(rule["body"].as_str().unwrap_or_default());
        let (action, about) = (rule["action"].as_str(), rule["predicate"][0].as_str());
        let detail = &rule["predicate"][1];
        match (action, about) {
            (Some("booking"), _) => notices.push(body),
            (Some("deny_booking"), Some("new_patient")) if !patient.known => {}
            (Some("deny_booking"), Some("patient_age"))
                if age_allowed(detail, patient.born, today) => {}
            (_, Some("new_patient")) => {
                return Err(tr!(
                    en: "new patients only: {body}",
                    de: "nur für neue Patienten: {body}",
                    fr: "réservé aux nouveaux patients : {body}",
                    it: "solo per nuovi pazienti: {body}",
                ));
            }
            (_, Some("patient_age")) => {
                return Err(tr!(
                    en: "the patient's age may not be accepted: {body}",
                    de: "Das Alter der Person ist möglicherweise nicht zulässig: {body}",
                    fr: "l'âge du patient n'est peut-être pas accepté : {body}",
                    it: "l'età del paziente potrebbe non essere accettata: {body}",
                ));
            }
            _ => {
                return Err(tr!(
                    en: "the practice has a requirement: {body}",
                    de: "Die Praxis stellt eine Bedingung: {body}",
                    fr: "le cabinet pose une condition : {body}",
                    it: "lo studio pone una condizione: {body}",
                ));
            }
        }
    }
    Ok(notices)
}

/// Patient details that the booking requires but the account doesn't have.
/// Like the website, this ignores Doctolib's "incomplete account" flag, which
/// also covers details the practice doesn't need.
///
/// France and Italy need more to identify a patient. These rules come from the
/// website's code; nobody has tried them with a real account yet.
fn missing(form: &Value, country: Country) -> Vec<String> {
    let (draft, patient) = (&form["draft"], &form["patient"]);
    let fields = &draft["booking_requirements"]["fields"];
    let french = country == Country::France;
    let wanted = |field: &str| fields[field].as_bool() == Some(true);
    let gender = ["gender", "legal_gender", "biological_sex"];
    let lacks = |field: &str| blank(&patient[field]);
    let gender = gender.into_iter().all(lacks);
    let born = lacks("city_of_birth_id") && lacks("country_of_birth_id");
    let born = born && patient["place_of_birth_unknown"] != true;
    let identifier = "national_health_identifier";
    let unidentified = lacks(identifier) && blank(&draft[identifier]);
    let details = [
        (
            lacks("first_name"),
            tr!(
                en: "first name",
                de: "Vorname",
                fr: "prénom",
                it: "nome",
            ),
        ),
        (
            lacks("last_name"),
            tr!(
                en: "last name",
                de: "Nachname",
                fr: "nom",
                it: "cognome",
            ),
        ),
        (
            lacks("birthdate"),
            tr!(
                en: "date of birth",
                de: "Geburtsdatum",
                fr: "date de naissance",
                it: "data di nascita",
            ),
        ),
        (
            gender,
            tr!(
                en: "gender",
                de: "Geschlecht",
                fr: "sexe",
                it: "sesso",
            ),
        ),
        (
            (french || wanted("requires_maiden_name")) && lacks("maiden_name"),
            tr!(
                en: "birth name",
                de: "Geburtsname",
                fr: "nom de naissance",
                it: "cognome di nascita",
            ),
        ),
        (
            french && born,
            tr!(
                en: "place of birth",
                de: "Geburtsort",
                fr: "lieu de naissance",
                it: "luogo di nascita",
            ),
        ),
        (
            country == Country::Italy && unidentified,
            tr!(
                en: "Italian tax code (codice fiscale)",
                de: "italienische Steuernummer (Codice fiscale)",
                fr: "code fiscal italien (codice fiscale)",
                it: "codice fiscale",
            ),
        ),
    ];
    let lacking = details.into_iter().filter(|(lacks, _)| *lacks);
    lacking.map(|(_, name)| name).collect()
}

/// The patient's address, if the practice requires one. Missing parts are
/// taken from `given` and written into the form, as on the website.
pub(super) fn complete_address(
    form: &mut Value,
    given: Option<&Address>,
) -> Result<Option<Address>, Error> {
    let fields = &form["draft"]["booking_requirements"]["fields"];
    if fields["requires_postal_address_fields"] != true {
        return Ok(None);
    }
    let given = given.cloned().unwrap_or_default();
    let patient = &mut form["patient"];
    let mut part = |field: &str, given: Option<String>| {
        if blank(&patient[field]) {
            patient[field] = given.ok_or(Error::AddressMissing)?.into();
        }
        let own = &patient[field];
        let own = own.as_str().map_or_else(|| own.to_string(), str::to_owned);
        Ok::<_, Error>(Some(own))
    };
    Ok(Some(Address {
        street: part("address", given.street)?,
        zipcode: part("zipcode", given.zipcode)?,
        city: part("city", given.city)?,
    }))
}

/// Whether the practice has to approve the appointment.
pub(super) fn is_request(form: &Value) -> bool {
    form["draft"]["slot"]["vm_bookable_on_request"] == true
}

/// The practice's yes/no questions. Leaves out the social security number if
/// Doctolib already has it, like the website.
fn answers(form: &Value) -> impl Iterator<Item = &Value> {
    let known = !blank(&form["patient"]["ssn"]);
    let all = &form["draft"]["booking_requirements"]["qualification_answers"];
    let all = all.as_array().into_iter().flatten();
    all.filter(move |answer| !known || answer["predicate"][0] != "social_security_number")
}

/// Why the booking has to be completed on the website, if it does.
pub(super) fn obstacle(form: &Value, country: Country) -> Option<String> {
    let draft = &form["draft"];
    let wants = &draft["booking_requirements"];
    let fields = &wants["fields"];
    let yes = |value: &Value| value.as_bool() == Some(true);
    let list = |value: &Value| value.as_array().cloned().unwrap_or_default();
    let open = list(&wants["custom_fields"]).into_iter().any(|field| {
        let id = field["id"].as_str().map(str::to_owned);
        let id = id.unwrap_or_else(|| field["id"].to_string());
        field["required"] != false && blank(&wants["custom_fields_values"][id])
    });
    let unanswered = answers(form).any(|answer| answer["value"].is_null());
    let checks = [
        (
            !draft.is_object(),
            tr!(
                en: "Doctolib requires another step first",
                de: "Doctolib verlangt vorher einen weiteren Schritt",
                fr: "Doctolib demande d'abord une autre étape",
                it: "Doctolib richiede prima un altro passaggio",
            ),
        ),
        (
            yes(&draft["rejected"]),
            tr!(
                en: "the slot is no longer available",
                de: "Der Termin ist nicht mehr verfügbar",
                fr: "le créneau n'est plus disponible",
                it: "l'orario non è più disponibile",
            ),
        ),
        (
            !blank(&draft["error_message"]),
            tr!(
                en: "Doctolib reported a problem with this booking",
                de: "Doctolib meldet ein Problem mit dieser Buchung",
                fr: "Doctolib signale un problème avec cette réservation",
                it: "Doctolib segnala un problema con questa prenotazione",
            ),
        ),
        (
            yes(&draft["payment_required"]),
            tr!(
                en: "it requires a payment",
                de: "Es ist eine Zahlung nötig",
                fr: "un paiement est nécessaire",
                it: "è richiesto un pagamento",
            ),
        ),
        (
            yes(&fields["requires_referrer"]),
            tr!(
                en: "it requires a referral",
                de: "Es ist eine Überweisung nötig",
                fr: "un courrier d'adressage est nécessaire",
                it: "è richiesta un'impegnativa",
            ),
        ),
        (
            !blank(&wants["patient_questions"]) || open || unanswered,
            tr!(
                en: "the practice has questions for you",
                de: "Die Praxis hat Fragen an Sie",
                fr: "le cabinet a des questions à vous poser",
                it: "lo studio ha delle domande per te",
            ),
        ),
    ];
    if let Some((_, why)) = checks.into_iter().find(|(is, _)| *is) {
        return Some(why);
    }
    let missing = missing(form, country);
    let list = missing.join(", ");
    (!missing.is_empty()).then(|| {
        tr!(
            en: "the patient's Doctolib account is missing: {list}",
            de: "Im Doctolib-Konto fehlen Angaben zur Person: {list}",
            fr: "il manque des informations sur le patient dans le compte Doctolib : {list}",
            it: "nell'account Doctolib mancano dati del paziente: {list}",
        )
    })
}

/// Builds the confirmation from the form as Doctolib filled it in.
pub(super) fn confirmation(form: &Value, new_patient: bool, country: Country) -> Value {
    let (draft, patient) = (&form["draft"], &form["patient"]);
    let wants = &draft["booking_requirements"];
    let mut person = serde_json::Map::new();
    for field in [
        "uuid",
        "authorization_access_declaration",
        "address",
        "biological_sex",
        "birthdate",
        "city_of_birth_id",
        "city",
        "country_of_birth_id",
        "email",
        "first_name",
        "gender",
        "legal_gender",
        "insurance_sector",
        "last_name",
        "maiden_name",
        "phone_number",
        "place_of_birth_unknown",
        "national_health_identifier",
        "zipcode",
    ] {
        // Someone else's address doesn't count as the patient's.
        let own = patient[format!("has_own_{field}")] != false;
        if own && !blank(&patient[field]) {
            person.insert(field.to_owned(), patient[field].clone());
        }
    }
    if country == Country::Italy {
        let field = "national_health_identifier";
        if !blank(&draft[field]) {
            person.insert(field.to_owned(), draft[field].clone());
        }
        person.insert(format!("should_save_{field}"), false.into());
    }
    let consented = patient["consented"].as_bool() == Some(true);
    person.insert("consented".to_owned(), consented.into());
    person.insert("consented_at".to_owned(), consented.into());
    let answers = answers(form).map(|answer| {
        let id = &answer["id"];
        let id = id.as_str().map_or_else(|| id.to_string(), str::to_owned);
        (id, answer["value"].clone())
    });
    let known = patient["new_patient"].as_bool();
    let mut body = json!({
        "account": { "patient_question_answers_attributes": [] },
        "patient": {},
        "master_patient": person,
        "draft": {
            "qualification_answers": answers.collect::<serde_json::Map<_, _>>(),
            "new_patient": known.unwrap_or(new_patient),
            "profile_id": form["profile"]["id"],
        },
    });
    // Doctolib omits the values if there are none.
    if let Some(values) = wants.get("custom_fields_values").filter(|v| !v.is_null()) {
        body["draft"]["custom_fields_values"] = values.clone();
    }
    body
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    #[test]
    fn reads_notices() {
        let info =
            json!({ "action": "booking", "body": "<p>Bitte <b>nüchtern</b>&nbsp;kommen</p>" });
        let new = json!({ "action": "deny_booking", "predicate": ["new_patient"], "body": "Neu" });
        let other = json!({ "action": "deny_booking", "predicate": ["other"], "body": "?" });
        let today = date(2027, 1, 20);
        let read = |rules: &[&Value], known| {
            let patient = Patient {
                known,
                born: None,
                address: None,
            };
            notices(&json!(rules), &patient, today)
        };
        assert_eq!(
            read(&[&info, &new], false).unwrap(),
            ["Bitte nüchtern kommen"]
        );
        assert_eq!(read(&[&new], true).unwrap_err(), "new patients only: Neu");
        assert!(
            read(&[&other], false)
                .unwrap_err()
                .ends_with("requirement: ?")
        );
        assert_eq!(read(&[], false).unwrap(), [""; 0]);

        let refused = |operator: &str, age: u32, unit: &str, born: Option<Date>| {
            let detail = json!({ "operator": operator, "age": age, "unit": unit });
            let rule = json!({ "action": "deny_booking", "predicate": ["patient_age", detail] });
            let patient = Patient {
                known: false,
                born,
                address: None,
            };
            notices(&json!([rule]), &patient, today).is_err()
        };
        let born = Some(date(2009, 1, 21));
        // The patient is 17 and turns 18 tomorrow.
        assert!(!refused("lt", 16, "year", born) && refused("lt", 18, "years", born));
        assert!(!refused("gt", 18, "year", born) && refused("gt", 16, "year", born));
        assert!(!refused("gt", 216, "month", born) && refused("gt", 214, "months", born));
        // When in doubt, leave it to the website.
        assert!(refused("gt", 17, "year", born) && refused("gt", 99, "year", None));
        assert!(refused("gt", 99, "week", born) && refused("eq", 99, "year", born));
    }

    /// A form that is ready to confirm.
    fn form() -> Value {
        json!({
            "draft": { "slot": {}, "booking_requirements": {
                "fields": { "requires_gender": true },
                "custom_fields": [{ "id": 5 }, { "id": "6", "required": false }],
                "custom_fields_values": { "5": "x" },
                "qualification_answers": [{ "id": 8, "value": true }],
            } },
            "patient": {
                "uuid": "u", "first_name": "Erika", "last_name": "Muster",
                "birthdate": "1990-01-01", "gender": false, "email": "a@example.org",
                "has_own_email": false, "phone_number": "1", "consented": true,
            },
            "profile": { "id": 9 },
        })
    }

    #[test]
    fn leaves_open_questions_to_the_website() {
        assert_eq!(obstacle(&form(), Country::Germany), None);
        for (pointer, value) in [
            ("/draft", Value::Null),
            ("/draft/rejected", json!(true)),
            ("/draft/error_message", json!("x")),
            ("/draft/payment_required", json!(true)),
            (
                "/draft/booking_requirements/fields/requires_referrer",
                json!(true),
            ),
            (
                "/draft/booking_requirements/patient_questions",
                json!([{ "id": 1 }]),
            ),
            (
                "/draft/booking_requirements/custom_fields_values",
                json!({}),
            ),
            (
                "/draft/booking_requirements/qualification_answers",
                json!([{ "id": 1 }]),
            ),
            ("/patient/gender", Value::Null),
        ] {
            let mut form = form();
            let (parent, field) = pointer.rsplit_once('/').unwrap();
            form.pointer_mut(parent).unwrap()[field] = value;
            assert!(obstacle(&form, Country::Germany).is_some(), "{pointer}");
        }

        // Reports what's missing, but only if the practice requires it.
        let mut form = form();
        form["patient"]["is_complete"] = json!(false);
        assert_eq!(obstacle(&form, Country::Germany), None);
        let fields = &mut form["draft"]["booking_requirements"]["fields"];
        fields["requires_maiden_name"] = json!(true);
        form["patient"]["birthdate"] = Value::Null;
        let why = obstacle(&form, Country::Germany).unwrap();
        assert!(why.contains("missing: date of birth, birth name"), "{why}");
    }

    #[test]
    fn adds_the_address_only_if_required() {
        let given = Address::parse("Musterweg 1, 12345 Musterstadt").unwrap();
        let mut form = form();
        assert_eq!(complete_address(&mut form, Some(&given)).unwrap(), None);
        assert!(form["patient"]["address"].is_null());

        let fields = &mut form["draft"]["booking_requirements"]["fields"];
        fields["requires_postal_address_fields"] = json!(true);
        // Details from the account take precedence.
        form["patient"]["zipcode"] = json!(54321);
        let error = complete_address(&mut form, None).unwrap_err();
        assert_eq!(error.status(), "address_missing");
        let address = complete_address(&mut form, Some(&given)).unwrap().unwrap();
        assert_eq!(address.zipcode.as_deref(), Some("54321"));
        let sent = &confirmation(&form, true, Country::Germany)["master_patient"];
        assert_eq!(
            (&sent["address"], &sent["city"]),
            (&json!("Musterweg 1"), &json!("Musterstadt"))
        );

        for text in [
            "",
            "Musterweg 1",
            "Musterweg 1, Musterstadt",
            "Musterweg 1, 123 M",
            ", 12345 M",
        ] {
            assert_eq!(Address::parse(text), None, "{text}");
        }
    }

    #[test]
    fn confirms_the_prefilled_form() {
        let body = confirmation(&form(), true, Country::Germany);
        assert_eq!(
            body["master_patient"],
            json!({
                "uuid": "u", "first_name": "Erika", "last_name": "Muster",
                "birthdate": "1990-01-01", "gender": false, "phone_number": "1",
                "consented": true, "consented_at": true,
            })
        );
        assert_eq!(
            body["draft"],
            json!({
                "qualification_answers": { "8": true }, "new_patient": true,
                "custom_fields_values": { "5": "x" }, "profile_id": 9,
            })
        );
        let mut empty = form();
        empty["draft"]["booking_requirements"]["custom_fields_values"] = Value::Null;
        let draft = &confirmation(&empty, true, Country::Germany)["draft"];
        assert_eq!(draft.get("custom_fields_values"), None);
        // Doctolib's own answer on whether the patient is new wins.
        let mut form = form();
        form["patient"]["new_patient"] = json!(false);
        assert_eq!(
            confirmation(&form, true, Country::Germany)["draft"]["new_patient"],
            false
        );
    }

    #[test]
    fn asks_for_what_each_country_needs() {
        let why = |form: &Value, country| obstacle(form, country).unwrap_or_default();
        let mut form = form();
        let french = why(&form, Country::France);
        assert!(
            french.ends_with("missing: birth name, place of birth"),
            "{french}"
        );
        form["patient"]["maiden_name"] = json!("Muster");
        form["patient"]["place_of_birth_unknown"] = json!(false);
        let french = why(&form, Country::France);
        assert!(french.ends_with("missing: place of birth"), "{french}");
        form["patient"]["place_of_birth_unknown"] = json!(true);
        assert_eq!(why(&form, Country::France), "");

        let italian = why(&form, Country::Italy);
        assert!(italian.ends_with("(codice fiscale)"), "{italian}");
        form["draft"]["national_health_identifier"] = json!("MSTRKE90A41Z112X");
        assert_eq!(why(&form, Country::Italy), "");
        let sent = &confirmation(&form, true, Country::Italy)["master_patient"];
        assert_eq!(sent["national_health_identifier"], "MSTRKE90A41Z112X");
        assert_eq!(sent["should_save_national_health_identifier"], false);
    }

    #[test]
    fn skips_the_social_security_number_if_known() {
        let mut form = form();
        let answers = json!([{ "id": 8, "predicate": ["social_security_number"] }]);
        form["draft"]["booking_requirements"]["qualification_answers"] = answers;
        assert!(obstacle(&form, Country::Germany).is_some());
        form["patient"]["ssn"] = json!("1");
        assert_eq!(obstacle(&form, Country::Germany), None);
        let draft = &confirmation(&form, true, Country::Germany)["draft"];
        assert_eq!(draft["qualification_answers"], json!({}));
    }
}
