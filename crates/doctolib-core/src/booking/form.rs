//! What Doctolib and the practice want to know for a booking.

use jiff::Unit;
use jiff::civil::Date;
use serde_json::{Value, json};

use crate::Error;
use crate::model::Address;

/// Whether there is nothing in an answer, or only `null`.
pub(super) fn blank(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(text) => text.is_empty(),
        Value::Array(list) => list.iter().all(blank),
        Value::Object(map) => map.values().all(blank),
        _ => false,
    }
}

/// The text of a notice, which can have HTML.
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

/// What a practice wants to know about a patient.
pub(super) struct Patient {
    /// Whether the patient was there before.
    pub known: bool,
    pub born: Option<Date>,
    /// The address, for a practice that wants one.
    pub address: Option<Address>,
}

/// Whether a rule about the age does not keep the patient from booking. It
/// names the age that is refused, like `gt` 17 `year`. `false` if in doubt.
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

/// The notices of the practice for an appointment. Fails if one of them does
/// not allow it, or asks something.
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
                return Err(format!("it is for new patients only: {body}"));
            }
            (_, Some("patient_age")) => {
                return Err(format!("the age of the patient may not fit: {body}"));
            }
            _ => return Err(format!("the practice has a condition: {body}")),
        }
    }
    Ok(notices)
}

/// The details of the patient that a booking needs and the account lacks. Like
/// the website, it does not care whether Doctolib calls the account complete:
/// that is also about details that the practice does not want.
fn missing(patient: &Value, fields: &Value) -> Vec<&'static str> {
    let wanted = |field: &str| fields[field].as_bool() == Some(true);
    let gender = blank(&patient["gender"]) && blank(&patient["legal_gender"]);
    let lacks = |field: &str| blank(&patient[field]);
    let details = [
        (lacks("first_name"), "first name"),
        (lacks("last_name"), "last name"),
        (lacks("birthdate"), "date of birth"),
        (gender, "gender"),
        (
            wanted("requires_maiden_name") && lacks("maiden_name"),
            "birth name",
        ),
    ];
    let lacking = details.into_iter().filter(|(lacks, _)| *lacks);
    lacking.map(|(_, name)| name).collect()
}

/// The address of the patient, if the practice wants it. Takes what the account
/// lacks from `given`, and puts it into the form, like the website.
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

/// Why the website has to finish a booking, if it has to.
pub(super) fn obstacle(form: &Value) -> Option<String> {
    let (draft, patient) = (&form["draft"], &form["patient"]);
    let wants = &draft["booking_requirements"];
    let fields = &wants["fields"];
    let yes = |value: &Value| value.as_bool() == Some(true);
    let list = |value: &Value| value.as_array().cloned().unwrap_or_default();
    let open = list(&wants["custom_fields"]).into_iter().any(|field| {
        let id = field["id"].as_str().map(str::to_owned);
        let id = id.unwrap_or_else(|| field["id"].to_string());
        field["required"] != false && blank(&wants["custom_fields_values"][id])
    });
    let unanswered = list(&wants["qualification_answers"]);
    let unanswered = unanswered.iter().any(|answer| answer["value"].is_null());
    let checks = [
        (!draft.is_object(), "Doctolib requires another step first"),
        (yes(&draft["rejected"]), "the time is no longer available"),
        (
            !blank(&draft["error_message"]),
            "Doctolib reports a problem with this booking",
        ),
        (yes(&draft["payment_required"]), "it requires a payment"),
        (
            yes(&draft["slot"]["vm_bookable_on_request"]),
            "the practice has to approve it first",
        ),
        (yes(&fields["requires_referrer"]), "it requires a referral"),
        (
            !blank(&wants["patient_questions"]) || open || unanswered,
            "the practice has questions for you",
        ),
    ];
    if let Some((_, why)) = checks.into_iter().find(|(is, _)| *is) {
        return Some(why.to_owned());
    }
    let missing = missing(patient, fields);
    let list = missing.join(", ");
    (!missing.is_empty()).then(|| format!("the patient has no {list} in the account at Doctolib"))
}

/// What confirms the appointment: the form as Doctolib filled it in.
pub(super) fn confirmation(form: &Value, new_patient: bool) -> Value {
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
        // An address of somebody else is not one of the patient.
        let own = patient[format!("has_own_{field}")] != false;
        if own && !blank(&patient[field]) {
            person.insert(field.to_owned(), patient[field].clone());
        }
    }
    let consented = patient["consented"].as_bool() == Some(true);
    person.insert("consented".to_owned(), consented.into());
    person.insert("consented_at".to_owned(), consented.into());
    let answers = wants["qualification_answers"].as_array();
    let answers = answers.into_iter().flatten().map(|answer| {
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
    // Doctolib names no values if there are none.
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
        assert_eq!(
            read(&[&new], true).unwrap_err(),
            "it is for new patients only: Neu"
        );
        assert!(
            read(&[&other], false)
                .unwrap_err()
                .ends_with("condition: ?")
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
        // The patient is 17, and 18 tomorrow.
        assert!(!refused("lt", 16, "year", born) && refused("lt", 18, "years", born));
        assert!(!refused("gt", 18, "year", born) && refused("gt", 16, "year", born));
        assert!(!refused("gt", 216, "month", born) && refused("gt", 214, "months", born));
        // In doubt, the website decides.
        assert!(refused("gt", 17, "year", born) && refused("gt", 99, "year", None));
        assert!(refused("gt", 99, "week", born) && refused("eq", 99, "year", born));
    }

    /// A form that can be confirmed.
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
        assert_eq!(obstacle(&form()), None);
        for (pointer, value) in [
            ("/draft", Value::Null),
            ("/draft/rejected", json!(true)),
            ("/draft/error_message", json!("x")),
            ("/draft/payment_required", json!(true)),
            ("/draft/slot/vm_bookable_on_request", json!(true)),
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
            assert!(obstacle(&form).is_some(), "{pointer}");
        }

        // It names what is missing, if the practice wants it.
        let mut form = form();
        form["patient"]["is_complete"] = json!(false);
        assert_eq!(obstacle(&form), None);
        let fields = &mut form["draft"]["booking_requirements"]["fields"];
        fields["requires_maiden_name"] = json!(true);
        form["patient"]["birthdate"] = Value::Null;
        let why = obstacle(&form).unwrap();
        assert!(why.contains("no date of birth, birth name in"), "{why}");
    }

    #[test]
    fn adds_the_address_only_if_the_practice_wants_it() {
        let given = Address::parse("Musterweg 1, 12345 Musterstadt").unwrap();
        let mut form = form();
        assert_eq!(complete_address(&mut form, Some(&given)).unwrap(), None);
        assert!(form["patient"]["address"].is_null());

        let fields = &mut form["draft"]["booking_requirements"]["fields"];
        fields["requires_postal_address_fields"] = json!(true);
        // What the account has goes first.
        form["patient"]["zipcode"] = json!(54321);
        let error = complete_address(&mut form, None).unwrap_err();
        assert_eq!(error.status(), "address_missing");
        let address = complete_address(&mut form, Some(&given)).unwrap().unwrap();
        assert_eq!(address.zipcode.as_deref(), Some("54321"));
        let sent = &confirmation(&form, true)["master_patient"];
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
    fn confirms_what_doctolib_filled_in() {
        let body = confirmation(&form(), true);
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
        let draft = &confirmation(&empty, true)["draft"];
        assert_eq!(draft.get("custom_fields_values"), None);
        // Doctolib knows better whether the patient is new.
        let mut form = form();
        form["patient"]["new_patient"] = json!(false);
        assert_eq!(confirmation(&form, true)["draft"]["new_patient"], false);
    }
}
