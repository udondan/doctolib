//! Search and profile tests with handwritten responses.

mod common;

use std::time::{Duration, SystemTime};

use axum::Json;
use axum::http::request::Parts;
use axum::response::{IntoResponse as _, Response};
use common::Server;
use doctolib_core::model::Closed;
use doctolib_core::{Age, Client, Country, Gender, Insurance, SearchQuery};
use serde_json::{Value, json};

fn answer(parts: &Parts, body: &str) -> Response {
    let body: Value = serde_json::from_str(body).unwrap_or_default();
    Json(match parts.uri.path() {
        "/search" => places(parts.uri.query().unwrap()),
        "/patient-health-search/api/v1/autocomplete" => keywords(body["query"].as_str().unwrap()),
        "/patient-health-search/api/v1/hcp/search" => found(&body),
        "/profiles/erika-muster.json" => page(),
        "/profiles/no-page.json" => json!({ "error": "none" }),
        _ => profile(),
    })
    .into_response()
}

/// The public profile page, including a practice that isn't on the profile.
fn page() -> Value {
    let hours = |day: u32, ranges: Value, enabled: bool| json!({ "day": day, "ranges": ranges, "enabled": enabled });
    json!({ "data": {
        "profile": {
            "bio": " Willkommen \n\n in der Praxis.", "website_url": "",
            "languages": [{ "iso_code": "de" }, { "iso_code": "gb" }, {}],
        },
        "details": [
            { "practice_id": 3, "payment_means": { "card": true, "cash": false } },
            { "practice_id": 4, "payment_means": { "check": true } },
        ],
        "places": [
            { "practice_ids": [4], "access_informations": ["Erdgeschoss"] },
            {
                "practice_ids": [3],
                "opening_hours": [
                    hours(0, json!([["10:00", "12:00"]]), true),
                    hours(1, json!([["08:00", "12:00"], ["14:00", "18:00"]]), true),
                    hours(2, json!([["08:00", "12:00"]]), false),
                    hours(3, json!([]), true),
                ],
                "stations": [
                    { "name": "U Musterplatz", "lines": ["U6", "M1"] },
                    { "name": "Musterweg", "lines": null }, { "lines": ["9"] },
                ],
                "access_informations": ["1.OG ohne Aufzug\n", " "],
            },
        ],
    } })
}

fn places(query: &str) -> Value {
    let name = if query.contains("musterweg") {
        ""
    } else {
        "Musterstadt"
    };
    let place = |lat: &str| {
        json!([{
            "name": name, "display_name": "Musterstadt, Hessen, Deutschland", "lat": lat, "lon": "8.1",
            // South, north, west, east. The western edge is closer than the
            // margin.
            "boundingbox": ["50.0", "50.3", "8.09", "8.4"],
        }])
    };
    if query.contains("nirgendwo") {
        json!([])
    } else if query.contains("kaputt") {
        place("north")
    } else {
        place("50.1")
    }
}

fn keywords(text: &str) -> Value {
    let entries = match text {
        "Dermatologe" => json!([
            { "slug": "kinderhautarzt", "name": "Kinderhautarzt" },
            { "slug": "hautarzt", "name": "Hautarzt / Dermatologe" },
        ]),
        "zahnmedizin" | "zahn" | "seltenes-fach" => {
            json!([{ "slug": "prophylaxe", "name": "Prophylaxe" }])
        }
        _ => json!([]),
    };
    json!({ "searchEntries": entries, "profiles": [] })
}

fn found(body: &Value) -> Value {
    // No results near the location, but some in the country.
    let place = &body["location"]["place"]["name"];
    let elsewhere = body["keyword"] == "seltenes-fach" && *place != "Deutschland";
    if body["keyword"] == "zahn" || elsewhere {
        return json!({ "total": 0, "healthcareProviders": [] });
    }
    json!({ "total": 41, "healthcareProviders": [
        {
            "title": "Dr.", "firstName": "Erika", "name": "Muster", "gender": "female",
            "speciality": { "name": "Hautärztin", "slug": "hautarzt" },
            "location": {
                "address": "Musterweg 1", "zipcode": "12345", "city": "Musterstadt",
                "lat": 50.2, "lng": 8.1,
            },
            "languages": ["de", "gb"],
            "link": "/hautarzt/musterstadt/erika-muster?pid=practice-3",
            "references": { "practiceId": 3 },
            "matchedVisitMotive": {
                "visitMotiveId": 1, "name": "Kontrolle ", "allowNewPatients": true,
                "agendaIds": [2],
                "fee": { "amount": 35.0, "type": "UNIQUE" },
            },
            "regulationSector": "contracted_1",
            "onlineBooking": { "agendaIds": [2, 4], "telehealth": true },
        },
        {
            "name": "Praxis Beispiel",
            "matchedVisitMotive": { "visitMotiveId": 5, "name": "Beratung", "fee": { "amount": 20.0, "type": "FROM" } },
            "onlineBooking": { "agendaIds": [6] },
        },
        { "name": "Praxis ohne Termine", "matchedVisitMotive": null, "onlineBooking": null },
    ] })
}

fn profile() -> Value {
    json!({ "data": {
        "profile": { "name_with_title": "Dr. Erika Muster", "speciality": { "name": "Hautarzt" } },
        "places": [{
            "name": "", "address": "Musterweg 1", "zipcode": "12345", "city": "Musterstadt",
            "landline_number": "069 0000", "practice_ids": [3],
        }],
        "visit_motives": [
            { "id": 1, "name": "Kontrolle", "age_referral_restrictions": [
                { "insurance_sector": "private", "agenda_ids": [21], "age": { "operator": "lt", "age": 6, "unit": "years" } },
                { "agenda_ids": [20] },
            ], "configurations": [
                { "insurance": "public", "disabled": false, "fee_id": 7 },
                { "insurance": "private", "disabled": false, "fee_id": 8 },
                { "insurance": "private", "disabled": false },
                // A calendar either has its own rules or uses the general
                // ones.
                { "insurance": "public", "agenda_id": 21, "online_booking_status": "disabled" },
                { "insurance": "private", "agenda_id": 21 },
            ] },
            { "id": 3, "name": "Sprechstunde", "configurations": [
                { "insurance": "public", "disabled": false, "online_booking_status": "enabled_for_all" },
                { "insurance": "public", "agenda_id": 20, "online_booking_status": "disabled" },
                { "insurance": "private", "disabled": true },
                { "insurance": "private", "agenda_id": 20, "disabled": false },
            ] },
            { "id": 2, "name": "Beratung", "configurations": [
                { "insurance": "public", "disabled": true },
            ] },
            { "id": 9, "name": "Ohne Kalender" },
        ],
        "fees": [
            { "id": 7, "min_price": "50.0", "max_price": null, "is_fixed": true },
            { "id": 8, "min_price": "35.0", "max_price": "70.5", "is_fixed": false },
            { "id": 9, "min_price": "1.0" },
        ],
        "agendas": [
            { "id": 20, "practice_id": 3, "visit_motive_ids": [1, 2, 3] },
            { "id": 21, "practice_id": 3, "visit_motive_ids": [1] },
        ],
    } })
}

fn query(specialty: &str) -> SearchQuery {
    SearchQuery {
        specialty: specialty.to_owned(),
        location: "Musterstadt".to_owned(),
        page: 1,
        ..SearchQuery::default()
    }
}

/// Paths, queries and bodies of the requests received.
fn received(server: &Server) -> Vec<(String, String)> {
    let requests = server.requests.lock().unwrap();
    let show = |(parts, body): &(Parts, String)| (parts.uri.to_string(), body.clone());
    requests.iter().map(show).collect()
}

async fn status(client: &Client, query: &SearchQuery) -> &'static str {
    client.search(query).await.unwrap_err().status()
}

#[tokio::test]
async fn filters_by_gender() {
    let server = Server::start(answer).await;
    let names = async |gender| {
        let query = SearchQuery {
            gender: Some(gender),
            ..query("Dermatologe")
        };
        let page = server.client().search(&query).await.unwrap();
        // Doctolib counts everyone.
        assert_eq!((page.total, page.gender), (41, Some(gender)));
        let names = page.results.into_iter().map(|result| result.name);
        names.collect::<Vec<_>>()
    };
    assert_eq!(names(Gender::Female).await, ["Dr. Erika Muster"]);
    // The gender of practices is unknown.
    assert_eq!(names(Gender::Male).await, [""; 0]);
}

#[tokio::test]
async fn searches_within_a_radius() {
    let server = Server::start(answer).await;
    let search = async |radius| {
        let query = SearchQuery {
            radius: Some(radius),
            ..query("Dermatologe")
        };
        server.client().search(&query).await
    };
    let page = search(12).await.unwrap();
    // The others have no coordinates.
    let distances: Vec<_> = page.results.iter().map(|found| found.distance).collect();
    assert_eq!(distances, [Some(11.1)]);
    assert_eq!((page.radius, page.total), (Some(12), 41));
    let (_, body) = received(&server).pop().unwrap();
    let body: Value = serde_json::from_str(&body).unwrap();
    let north = &body["location"]["place"]["viewport"]["northeast"]["lat"];
    assert!((north.as_f64().unwrap() - 50.208).abs() < 0.001);

    assert_eq!(search(11).await.unwrap().results.len(), 0);
    for radius in [0, 101] {
        assert_eq!(search(radius).await.unwrap_err().status(), "invalid_input");
    }
}

#[tokio::test]
async fn leaves_out_blocked_profiles() {
    let server = Server::start(answer).await;
    let query = SearchQuery {
        gender: Some(Gender::Female),
        blocked: vec!["erika-muster".to_owned()],
        ..query("Dermatologe")
    };
    let page = server.client().search(&query).await.unwrap();
    assert_eq!((page.results.len(), page.blocked, page.total), (0, 1, 41));
}

#[tokio::test]
async fn searches_for_a_specialty_near_a_location() {
    let server = Server::start(answer).await;
    let query = SearchQuery {
        languages: vec!["en".to_owned()],
        telehealth: true,
        page: 2,
        ..query("Dermatologe")
    };
    let result = server.client().search(&query).await.unwrap();
    assert_eq!(result.specialty.slug, "hautarzt");
    assert_eq!(result.location.name, "Musterstadt, Hessen, Deutschland");
    assert_eq!((result.total, result.page), (41, 2));

    let [erika, praxis, without] = &result.results[..] else {
        panic!("{result:?}")
    };
    assert_eq!(erika.name, "Dr. Erika Muster");
    assert_eq!(erika.specialty.as_deref(), Some("Hautärztin"));
    assert_eq!(erika.address.zipcode.as_deref(), Some("12345"));
    assert_eq!(erika.languages, ["de", "en"]);
    assert!(erika.telehealth);
    assert_eq!(erika.practice_id, Some(3));
    let url = erika.url.as_ref().unwrap();
    assert!(url.ends_with("/hautarzt/musterstadt/erika-muster?pid=practice-3"));
    let reason = erika.appointment_type.as_ref().unwrap();
    assert_eq!((reason.id, &*reason.name), (1, "Kontrolle"));
    assert_eq!(reason.agenda_ids, [2]);
    let price = reason.price.unwrap();
    assert_eq!((price.from, price.to), (35.0, Some(35.0)));
    let price = praxis.appointment_type.as_ref().unwrap().price.unwrap();
    assert_eq!((price.from, price.to), (20.0, None));
    // Without calendars of its own, the type uses those of the practice.
    assert_eq!(praxis.appointment_type.as_ref().unwrap().agenda_ids, [6]);
    assert_eq!(without.appointment_type, None);

    let requests = received(&server);
    let (geocoder, search) = (&requests[1], &requests[2]);
    assert_eq!(
        geocoder.0,
        "/search?q=musterstadt&countrycodes=de&format=jsonv2&limit=1"
    );
    assert!(search.0.ends_with("?page=1"), "Doctolib counts from 0");
    let body: Value = serde_json::from_str(&search.1).unwrap();
    assert_eq!(
        body["filters"],
        json!({ "languages": ["gb"], "telehealth": true })
    );
    assert_eq!(body["location"]["place"]["name"], "Musterstadt");
    let viewport = &body["location"]["place"]["viewport"];
    assert_eq!(
        viewport["southwest"],
        json!({ "lat": 50.0, "lng": 8.1 - 0.05 })
    );
    assert_eq!(viewport["northeast"], json!({ "lat": 50.3, "lng": 8.4 }));
    // Doctolib sees a browser, OpenStreetMap sees the application's name.
    let agent = |i: usize| server.requests.lock().unwrap()[i].0.headers["user-agent"].clone();
    assert_eq!(agent(1), doctolib_core::client::GEOCODER_USER_AGENT);
    assert_eq!(agent(2), doctolib_core::client::USER_AGENT);
}

#[tokio::test]
async fn tries_a_slug_before_the_closest_match() {
    let server = Server::start(answer).await;
    let client = server.client();
    let result = client.search(&query("zahnmedizin")).await.unwrap();
    assert_eq!(result.specialty.slug, "zahnmedizin");
    // The slug exists, but there is no one near the location.
    let result = client.search(&query("seltenes-fach")).await.unwrap();
    assert_eq!(result.specialty.slug, "seltenes-fach");
    assert_eq!(result.total, 0);
    // The slug doesn't exist, so the first suggestion is used.
    let result = client.search(&query("zahn")).await.unwrap();
    assert_eq!(result.specialty.slug, "prophylaxe");
}

#[tokio::test]
async fn reports_what_it_cannot_search() {
    let server = Server::start(answer).await;
    let client = server.client();
    let mut query = query("Dermatologe");
    query.page = 0;
    assert_eq!(status(&client, &query).await, "invalid_input");
    assert_eq!(server.count(), 0);
    query.page = 1;
    for (place, expected) in [
        (" ", "invalid_input"),
        ("Nirgendwo", "not_found"),
        ("Kaputt", "unexpected_answer"),
    ] {
        query.location = place.to_owned();
        assert_eq!(status(&client, &query).await, expected, "{place:?}");
    }
    query.location = "Musterstadt".to_owned();
    query.specialty = "Zauberer".to_owned();
    assert_eq!(status(&client, &query).await, "not_found");
}

#[tokio::test]
async fn searches_in_other_countries() {
    let mut server = Server::start(answer).await;
    let dir = tempfile::tempdir().unwrap();
    server.config.state_dir = Some(dir.path().to_owned());
    let german = server.client();
    german.location("Musterstadt").await.unwrap();
    let french = german.for_country(Country::France).unwrap();
    let query = SearchQuery {
        sectors: vec!["contracted_1".to_owned()],
        ..query("Dermatologe")
    };
    french.search(&query).await.unwrap();
    let requests = server.requests.lock().unwrap();
    let [_, keywords, geocoder, search] = &requests[..] else {
        panic!("{} requests", requests.len())
    };
    // The German location of the same name is a different one.
    let places = "/search?q=musterstadt&countrycodes=fr&format=jsonv2&limit=1";
    assert_eq!(geocoder.0.uri.to_string(), places);
    let language = keywords.0.headers["accept-language"].to_str().unwrap();
    assert!(language.starts_with("fr-FR"), "{language}");
    let body: Value = serde_json::from_str(&search.1).unwrap();
    assert_eq!(body["location"]["place"]["country"], "fr");
    assert_eq!(
        body["filters"],
        json!({ "regulationSector": ["CONTRACTED_1"] })
    );
}

#[tokio::test]
async fn supports_sectors_only_in_france() {
    let server = Server::start(answer).await;
    let german = server.client();
    let french = german.for_country(Country::France).unwrap();
    let mut query = query("Dermatologe");
    query.sectors = vec!["contracted_1".to_owned()];
    assert_eq!(status(&german, &query).await, "invalid_input");
    query.sectors = vec!["sector 1".to_owned()];
    assert_eq!(status(&french, &query).await, "invalid_input");
    assert_eq!(server.count(), 0);
}

#[tokio::test]
async fn looks_up_a_location_once() {
    let mut server = Server::start(answer).await;
    let dir = tempfile::tempdir().unwrap();
    server.config.state_dir = Some(dir.path().to_owned());
    let place = server.client().location("Musterstadt").await.unwrap();
    assert_eq!(
        server.client().location(" musterstadt ").await.unwrap(),
        place
    );
    assert_eq!(server.count(), 1);

    // An unusable cache file only costs an extra request.
    std::fs::write(dir.path().join("places.json"), "nonsense").unwrap();
    assert_eq!(
        server.client().location("Musterstadt").await.unwrap(),
        place
    );
    assert_eq!(server.count(), 2);
}

#[tokio::test]
async fn prints_full_addresses() {
    let server = Server::start(answer).await;
    let place = server.client().location("Musterweg 1").await.unwrap();
    assert_eq!(place.town, "Musterstadt, Hessen, Deutschland");
}

#[tokio::test]
async fn reads_the_public_profile_page() {
    let server = Server::start(answer).await;
    let client = server.client();
    let found = client.profile_page("/x/y/erika-muster?pid=practice-3");
    let found = found.await.unwrap();
    assert_eq!(
        found.description.as_deref(),
        Some("Willkommen\nin der Praxis.")
    );
    assert_eq!(
        (found.website, found.languages),
        (None, vec!["de".into(), "en".into()])
    );
    let [practice] = &found.practices[..] else {
        panic!("one practice")
    };
    assert_eq!(practice.payment, ["card"]);
    assert_eq!(practice.stations, ["U Musterplatz (U6, M1)", "Musterweg"]);
    assert_eq!(practice.access, ["1.OG ohne Aufzug"]);
    let hours = practice.opening_hours.iter();
    let hours: Vec<_> = hours
        .map(|opening| (opening.day.name(), opening.ranges.join(" ")))
        .collect();
    let monday = "08:00-12:00 14:00-18:00".to_owned();
    assert_eq!(hours, [("mon", monday), ("sun", "10:00-12:00".to_owned())]);

    // The rest is still returned without the page.
    let found = client.profile_page("/x/y/no-page").await.unwrap();
    assert_eq!(
        (found.languages.len(), found.appointment_types.len()),
        (0, 2)
    );
    let missing = found.details_error.unwrap();
    assert!(missing.contains("/profiles/no-page.json"), "{missing}");
}

#[tokio::test]
async fn reads_a_profile() {
    let server = Server::start(answer).await;
    let client = server.client();
    let path = "/hautarzt/musterstadt/erika-muster/?pid=practice-3";
    let found = client.profile(path).await.unwrap();
    assert_eq!(found.name, "Dr. Erika Muster");
    assert_eq!(found.specialty.as_deref(), Some("Hautarzt"));
    assert_eq!(found.url, format!("{}{path}", server.config.base_url));
    assert_eq!(found.practices[0].ids, [3]);
    assert_eq!(found.practices[0].name, None);
    // The others are disabled or not in any calendar.
    let [control, consultation] = &found.appointment_types[..] else {
        panic!("{found:?}")
    };
    assert_eq!(control.insurances, ["private", "public"]);
    assert_eq!(control.agenda_ids, [20, 21]);
    let closed = Closed {
        insurance: Some("public".to_owned()),
        agenda_ids: vec![21],
    };
    assert_eq!(control.closed, [closed]);
    assert_eq!(
        control.calendars(Some(Insurance::Public), false, None),
        [20]
    );
    assert_eq!(control.calendars(None, false, None), [20, 21]);
    let private = Some(Insurance::Private);
    assert_eq!(control.calendars(private, false, Age::parse("6")), [20, 21]);
    assert_eq!(control.calendars(private, false, Age::parse("5")), [20]);
    assert_eq!(
        (control.ages.len(), control.ages[0].from_months),
        (1, Some(72))
    );
    // Public insurance is accepted in general, but not in the only calendar.
    assert_eq!(consultation.insurances, ["private"]);
    let price = control.price.unwrap();
    assert_eq!((price.from, price.to), (35.0, Some(70.5)));
    assert_eq!(control.practice_ids, [3]);
    assert!(
        received(&server)[0]
            .0
            .ends_with("?profile_slug=erika-muster&locale=de")
    );

    for url in ["https://example.org/a/b", "/", "http://["] {
        let error = client.profile(url).await.unwrap_err();
        assert_eq!(error.status(), "invalid_input", "{url}");
    }
    assert_eq!(server.count(), 1);
}

#[tokio::test]
async fn caches_profiles() {
    let mut server = Server::start(answer).await;
    let state = tempfile::tempdir().unwrap();
    server.config.state_dir = Some(state.path().to_owned());
    let path = "/x/y/erika-muster";
    let requests = async |client: Client| {
        let before = server.count();
        let found = client.profile_page(path).await.unwrap();
        assert_eq!(found.languages, ["de", "en"]);
        server.count() - before
    };
    assert_eq!(requests(server.client()).await, 2);
    assert_eq!(requests(server.client()).await, 0);
    assert_eq!(requests(server.client().refresh(true)).await, 2);
    // Each country has its own profiles.
    let french = server.client().for_country(Country::France).unwrap();
    assert_eq!(requests(french).await, 2);

    let directory = state.path().join("profiles");
    let old = SystemTime::now() - Duration::from_hours(25);
    for file in std::fs::read_dir(&directory).unwrap() {
        // Windows requires write access for this.
        let file = std::fs::File::options()
            .write(true)
            .open(file.unwrap().path());
        file.unwrap().set_modified(old).unwrap();
    }
    assert_eq!(requests(server.client()).await, 2);
    // The outdated French ones have been deleted.
    let files = || std::fs::read_dir(&directory).unwrap().count();
    assert_eq!(files(), 2);

    // Broken files are loaded again, and a slug can't leave the directory.
    for file in std::fs::read_dir(&directory).unwrap() {
        std::fs::write(file.unwrap().path(), "{}").unwrap();
    }
    assert_eq!(requests(server.client()).await, 2);
    server.client().profile("/x/y/%2e%2e%2fz").await.unwrap();
    assert_eq!(files(), 2);

    // Without a usable directory, everything is loaded from Doctolib.
    std::fs::remove_dir_all(&directory).unwrap();
    std::fs::write(&directory, "a file").unwrap();
    assert_eq!(requests(server.client()).await, 2);
    assert_eq!(requests(server.client()).await, 2);
}
