//! What Doctolib and the practice want to know for a booking.

use serde_json::{Value, json};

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

/// The notices of the practice for an appointment. Fails if one of them does
/// not allow it, or asks something.
pub(super) fn notices(rules: &Value, known: bool) -> Result<Vec<String>, String> {
    let mut notices = Vec::new();
    for rule in rules.as_array().into_iter().flatten() {
        let body = plain(rule["body"].as_str().unwrap_or_default());
        let new_only = rule["predicate"][0] == "new_patient";
        match rule["action"].as_str() {
            Some("booking") => notices.push(body),
            Some("deny_booking") if new_only && !known => {}
            _ if new_only => return Err(format!("it is for new patients only: {body}")),
            _ => return Err(format!("the practice has a condition: {body}")),
        }
    }
    Ok(notices)
}

/// Why the website has to finish a booking, if it has to.
pub(super) fn obstacle(form: &Value) -> Option<&'static str> {
    let (draft, patient) = (&form["draft"], &form["patient"]);
    let wants = &draft["booking_requirements"];
    let fields = &wants["fields"];
    let yes = |value: &Value| value.as_bool() == Some(true);
    let list = |value: &Value| value.as_array().cloned().unwrap_or_default();
    let missing = |field: &str, value: &str| yes(&fields[field]) && blank(&patient[value]);
    let open = list(&wants["custom_fields"]).into_iter().any(|field| {
        let id = field["id"].as_str().map(str::to_owned);
        let id = id.unwrap_or_else(|| field["id"].to_string());
        field["required"] != false && blank(&wants["custom_fields_values"][id])
    });
    let unanswered = list(&wants["qualification_answers"]);
    let unanswered = unanswered.iter().any(|answer| answer["value"].is_null());
    let checks = [
        (!draft.is_object(), "Doctolib wants another step first"),
        (yes(&draft["rejected"]), "the time is not free any more"),
        (
            !blank(&draft["error_message"]),
            "Doctolib reports a problem with it",
        ),
        (yes(&draft["payment_required"]), "it needs a payment"),
        (
            yes(&draft["slot"]["vm_bookable_on_request"]),
            "the practice has to accept it first",
        ),
        (yes(&fields["requires_referrer"]), "it needs a referral"),
        (
            !blank(&wants["patient_questions"]) || open || unanswered,
            "the practice asks questions",
        ),
        (
            !yes(&patient["is_complete"])
                || missing("requires_gender", "gender")
                || missing("requires_maiden_name", "maiden_name")
                || missing("requires_postal_address_fields", "address"),
            "details of the patient are missing in the account",
        ),
    ];
    checks.into_iter().find(|(is, _)| *is).map(|(_, why)| why)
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
    json!({
        "account": { "patient_question_answers_attributes": [] },
        "patient": {},
        "master_patient": person,
        "draft": {
            "qualification_answers": answers.collect::<serde_json::Map<_, _>>(),
            "new_patient": known.unwrap_or(new_patient),
            "custom_fields_values": wants["custom_fields_values"],
            "profile_id": form["profile"]["id"],
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_notices() {
        let info =
            json!({ "action": "booking", "body": "<p>Bitte <b>nüchtern</b>&nbsp;kommen</p>" });
        let new = json!({ "action": "deny_booking", "predicate": ["new_patient"], "body": "Neu" });
        let age =
            json!({ "action": "deny_booking", "predicate": ["patient_age", {}], "body": "18" });
        let read = |rules: &[&Value], known| notices(&json!(rules), known);
        assert_eq!(
            read(&[&info, &new], false).unwrap(),
            ["Bitte nüchtern kommen"]
        );
        assert_eq!(
            read(&[&new], true).unwrap_err(),
            "it is for new patients only: Neu"
        );
        assert!(read(&[&age], false).unwrap_err().ends_with("condition: 18"));
        assert_eq!(notices(&Value::Null, false).unwrap(), [""; 0]);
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
                "uuid": "u", "is_complete": true, "gender": false, "email": "a@example.org",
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
            ("/patient/is_complete", json!(false)),
            ("/patient/gender", Value::Null),
        ] {
            let mut form = form();
            let (parent, field) = pointer.rsplit_once('/').unwrap();
            form.pointer_mut(parent).unwrap()[field] = value;
            assert!(obstacle(&form).is_some(), "{pointer}");
        }
    }

    #[test]
    fn confirms_what_doctolib_filled_in() {
        let body = confirmation(&form(), true);
        assert_eq!(
            body["master_patient"],
            json!({
                "uuid": "u", "gender": false, "phone_number": "1",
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
        // Doctolib knows better whether the patient is new.
        let mut form = form();
        form["patient"]["new_patient"] = json!(false);
        assert_eq!(confirmation(&form, true)["draft"]["new_patient"], false);
    }
}
