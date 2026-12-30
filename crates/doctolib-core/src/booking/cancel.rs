//! Cancels appointments of the user.

use reqwest::Method;
use serde_json::json;

use super::{choose_time, coming, unless_unsent};
use crate::model::OwnAppointment;
use crate::{Account, Error};

/// The reasons to cancel an appointment that Doctolib knows.
pub const CANCEL_REASONS: [&str; 6] = [
    "unspecified",
    "emergency",
    "sickness",
    "logistical_issue",
    "holidays",
    "commuting_issue",
];

impl Account {
    /// The next appointment of the user with that number or start, like
    /// `2027-01-31 09:00`.
    pub async fn appointment(&self, which: &str) -> Result<OwnAppointment, Error> {
        let _session = self.ready().await?;
        let is = |own: &OwnAppointment| {
            let start = std::slice::from_ref(&own.start);
            own.id.as_deref() == Some(which.trim()) || choose_time(start, which).is_some()
        };
        let mut found = coming(self.list().await?).filter(is);
        match (found.next(), found.next()) {
            (Some(own), None) => Ok(own),
            (None, _) => Err(Error::NotFound(format!(
                "you have no coming appointment {which:?}, see `doctolib appointments`"
            ))),
            (Some(_), Some(_)) => Err(Error::InvalidInput(
                "you have several appointments at that time: name the id of one, which \
                 `doctolib -o json appointments` shows"
                    .to_owned(),
            )),
        }
    }

    /// Cancels an appointment of [`Self::appointment`]. `reason` is one of
    /// [`CANCEL_REASONS`], and the practice can read `message`.
    pub async fn cancel(&self, id: &str, reason: &str, message: &str) -> Result<(), Error> {
        let plain = !id.is_empty()
            && id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_=".contains(c));
        if !plain || !CANCEL_REASONS.contains(&reason) {
            let message = format!("the reason must be one of {}", CANCEL_REASONS.join(", "));
            return Err(Error::InvalidInput(message));
        }
        let mut session = self.ready().await?;
        let path = format!("/account/appointments/{id}");
        let body = json!({ "reason": reason, "message": message });
        let sent = self.exchange(&mut session, Method::DELETE, &path, &[], Some(&body));
        let done = unless_unsent(sent.await)?.is_some_and(|reply| reply.success);
        let list = self.list().await.map_err(|_| Error::OutcomeUnknown)?;
        // The list tells whether it worked. If it is not whole, only together
        // with the answer.
        let more = list.more;
        match coming(list).find(|own| own.id.as_deref() == Some(id)) {
            Some(_) => Err(Error::NotCanceled),
            None if more && !done => Err(Error::OutcomeUnknown),
            None => Ok(()),
        }
    }
}
