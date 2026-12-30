//! What makes the window the same device for Doctolib the next time.
//!
//! Doctolib recognizes a browser by its cookies, and sends an email about each
//! new one. The window forgets everything, so these cookies are kept in the
//! keychain, without those of the session.

use wry::cookie::{Cookie, CookieBuilder};

/// How the cookies of a session start. They are not for the next time.
const SESSION: [&str; 7] = [
    "KEYCLOAK_IDENTITY",
    "KEYCLOAK_SESSION",
    "AUTH_SESSION_ID",
    "KC_RESTART",
    "KC_AUTH_",
    "_doctolib_idp_",
    "_doctolib_session",
];

/// The cookies of Doctolib at `host` to keep, one per line.
pub(super) fn keep(cookies: &[Cookie<'_>], host: &str) -> String {
    let site = host.strip_prefix("www.").unwrap_or(host);
    let ours = |cookie: &&Cookie<'_>| {
        let domain = cookie.domain().unwrap_or_default();
        let rest = domain.strip_suffix(site);
        rest.is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
            && !SESSION.iter().any(|name| cookie.name().starts_with(name))
    };
    let lines: Vec<String> = cookies.iter().filter(ours).map(Cookie::to_string).collect();
    lines.join("\n")
}

/// The kept cookies, for the window.
pub(super) fn restore(kept: &str, host: &str) -> Vec<Cookie<'static>> {
    let cookies = kept.lines().filter_map(|line| Cookie::parse(line).ok());
    let cookies = cookies.map(|cookie| {
        let cookie = cookie.into_owned();
        match cookie.domain().map(ToOwned::to_owned) {
            // A cookie of the whole site has a dot in front, which got lost.
            // `Cookie` removes one of the two again.
            Some(domain) if domain != host => CookieBuilder::from(cookie)
                .domain(format!("..{domain}"))
                .build(),
            _ => cookie,
        }
    });
    cookies.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_device_and_not_the_session() {
        let host = "www.doctolib.de";
        let cookies: Vec<Cookie<'_>> = [
            "device=a=b; Path=/; Domain=.doctolib.de; Secure; HttpOnly; Expires=Fri, 01 Jan 2100 00:00:00 GMT",
            "own=1; Path=/authn/; Domain=www.doctolib.de",
            "KEYCLOAK_IDENTITY=x; Domain=www.doctolib.de",
            "KEYCLOAK_SESSION_LEGACY=x; Domain=www.doctolib.de",
            "_doctolib_idp_access_token=x; Domain=www.doctolib.de",
            "_doctolib_session=x; Domain=www.doctolib.de",
            "other=x; Domain=.example.org",
            "fake=x; Domain=.notdoctolib.de",
            "none=x",
        ]
        .into_iter()
        .map(|text| Cookie::parse(text).unwrap())
        .collect();
        let restored = restore(&keep(&cookies, host), host);
        let names: Vec<_> = restored.iter().map(Cookie::name_value).collect();
        assert_eq!(names, [("device", "a=b"), ("own", "1")]);
        let domains: Vec<_> = restored.iter().filter_map(Cookie::domain).collect();
        assert_eq!(domains, [".doctolib.de", host]);
        assert_eq!(restored[1].path(), Some("/authn/"));
        let device = &restored[0];
        assert_eq!(
            (device.secure(), device.http_only()),
            (Some(true), Some(true))
        );
        assert_eq!(device.expires_datetime().unwrap().year(), 2100);
        assert_eq!(restore("", host).len(), 0);
    }
}
