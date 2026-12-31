//! Tools for booking and canceling, which the user has to enable first.

use doctolib_core::model::{Address, BookingPlan, OwnAppointment};
use doctolib_core::{CANCEL_REASONS, Country, Error, Insurance, Order};
use rmcp::handler::server::tool::schema_for_output;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use rmcp::schemars::{self, JsonSchema};
use rmcp::service::RequestContext;
use rmcp::{RoleServer, tool, tool_router};
use serde::{Deserialize, Serialize};

use super::{Server, Used, respond};
use crate::agent;
use crate::booking::late;
use crate::settings::AGENT_BOOKING;

/// Input of `doctolib_book`.
#[derive(Debug, Deserialize, JsonSchema)]
struct BookParams {
    /// The profile's `url`. If it contains a `pid`, only that practice is
    /// considered.
    url: String,
    /// Start time from `doctolib_slots` or `doctolib_earliest`, or in the form
    /// `2027-01-31 09:00`.
    time: String,
    /// Appointment type: its ID or part of its name. Optional if there is only
    /// one.
    appointment_type: Option<String>,
    /// The patient's insurance: `public` (gesetzlich) or `private` (privat).
    /// Defaults to the user's setting, then to the insurance saved in their
    /// account.
    insurance: Option<Insurance>,
    /// Whether the patient has been to this practice before. Defaults to
    /// false.
    #[serde(default)]
    existing_patient: bool,
    /// The patient: a person in the account, e.g. `Mia`. Defaults to the user.
    person: Option<String>,
    /// The patient's address, e.g. `Musterweg 1, 12345 Musterstadt`. Only
    /// needed after an `address_missing` error.
    address: Option<String>,
    /// Shows what would be booked without booking it. Reserves the slot for a
    /// moment to do so. Defaults to false.
    #[serde(default)]
    preview: bool,
}

/// Result of `doctolib_book`.
#[derive(Debug, Serialize, JsonSchema)]
struct Booking {
    /// Whether the appointment was booked or requested. False for a preview.
    booked: bool,
    /// The new appointment, including the ID for canceling it.
    appointment: Option<OwnAppointment>,
    /// Details of the booking, including the price and the practice's notices.
    plan: BookingPlan,
}

/// Input of `doctolib_cancel`.
#[derive(Debug, Deserialize, JsonSchema)]
struct CancelParams {
    /// Country whose site to use: `de` (Germany), `fr` (France) or `it`
    /// (Italy). Defaults to the user's setting, then `de`.
    country: Option<Country>,
    /// The appointment's `id` from `doctolib_appointments`, or its start time,
    /// e.g. `2027-01-31 09:00`.
    appointment: String,
    /// Reason to give the practice: `other`, `cannot_attend`, `not_available`,
    /// `not_needed` or `found_another`. Defaults to `other`.
    reason: Option<String>,
    /// Message to the practice, up to 160 characters.
    #[serde(default)]
    message: String,
    /// Shows the appointment without canceling it. Defaults to false.
    #[serde(default)]
    preview: bool,
}

/// Result of `doctolib_cancel`.
#[derive(Debug, Serialize, JsonSchema)]
struct Cancellation {
    /// Whether the appointment was canceled. False for a preview.
    canceled: bool,
    /// Whether it's less than 48 hours away, in which case the practice may
    /// charge a fee.
    late: bool,
    appointment: OwnAppointment,
}

/// Stops if the client has canceled the call.
fn stopped(context: &RequestContext<RoleServer>) -> Result<(), Error> {
    if context.ct.is_cancelled() {
        let message = "the call was canceled, nothing was changed";
        return Err(Error::InvalidInput(message.to_owned()));
    }
    Ok(())
}

impl Server {
    /// Renews the session if Doctolib ended it. Returns true if the caller
    /// should retry, which is safe because nothing was changed.
    async fn reopened<T>(
        &self,
        country: Country,
        result: &Result<T, Error>,
    ) -> Result<bool, Error> {
        let ended = matches!(result, Err(Error::LoginRequired));
        if ended {
            let mut open = self.account(country)?.appointments(false).await;
            if self.renewed(country, &mut open).await {
                open = self.account(country)?.appointments(false).await;
            }
            open?;
        }
        Ok(ended)
    }

    async fn book(
        &self,
        params: BookParams,
        used: &mut Used,
        context: &RequestContext<RoleServer>,
    ) -> Result<Booking, Error> {
        agent::allowed(&crate::env, AGENT_BOOKING)?;
        let address = params.address.as_deref().map(|text| {
            let message = "expected an address like Musterweg 1, 12345 Musterstadt";
            Address::parse(text).ok_or_else(|| Error::InvalidInput(message.to_owned()))
        });
        let settings = &self.context.settings;
        let country = self.country(Country::of_url(&params.url));
        let order = Order {
            insurance: settings.insurance(params.insurance, country, used),
            url: params.url,
            start: params.time,
            appointment_type: params.appointment_type,
            existing_patient: params.existing_patient,
            person: params.person,
            address: address.transpose()?,
        };
        let client = self.client(country).await?;
        // Doctolib only holds one reservation per account.
        let _alone = self.changes.lock().await;
        stopped(context)?;
        let mut reserved = self.account(country)?.reserve(&client, &order).await;
        if self.reopened(country, &reserved).await? {
            reserved = self.account(country)?.reserve(&client, &order).await;
        }
        let reservation = reserved?;
        let plan = reservation.plan.clone();
        // Once the confirmation is sent, there's no going back.
        let stop = stopped(context);
        let appointment = if params.preview || stop.is_err() {
            self.account(country)?.release().await?;
            stop?;
            None
        } else {
            Some(self.account(country)?.confirm(reservation).await?)
        };
        Ok(Booking {
            booked: appointment.is_some(),
            appointment,
            plan,
        })
    }

    async fn cancel(
        &self,
        params: CancelParams,
        context: &RequestContext<RoleServer>,
    ) -> Result<Cancellation, Error> {
        agent::allowed(&crate::env, AGENT_BOOKING)?;
        let _alone = self.changes.lock().await;
        let country = self.country(params.country);
        let mut done = self.cancel_once(&params, context).await;
        if self.reopened(country, &done).await? {
            done = self.cancel_once(&params, context).await;
        }
        done
    }

    async fn cancel_once(
        &self,
        params: &CancelParams,
        context: &RequestContext<RoleServer>,
    ) -> Result<Cancellation, Error> {
        let country = self.country(params.country);
        let mut own = self
            .account(country)?
            .appointment(&params.appointment)
            .await?;
        if !params.preview {
            let missing = "no ID for this appointment, please cancel it on the website";
            let missing = Error::NotFound(missing.to_owned());
            let id = own.id.as_deref().ok_or(missing)?;
            stopped(context)?;
            let reason = params.reason.as_deref().unwrap_or(CANCEL_REASONS[0]);
            self.account(country)?
                .cancel(id, reason, &params.message)
                .await?;
            own.canceled = true;
        }
        Ok(Cancellation {
            canceled: own.canceled,
            late: late(&own),
            appointment: own,
        })
    }
}

#[tool_router(router = booking_router, vis = "pub(super)")]
impl Server {
    #[tool(
        title = "Book an appointment",
        description = "Books a real appointment at a practice through the user's Doctolib account, for the user or someone else in their account. If the practice has to approve it (`on_request`), this only sends a request; the appointment is `pending` until the practice accepts it. Requests and bookings in France and Italy are new and untested, so tell the user to check the result on the website. Get the start time from doctolib_slots or doctolib_earliest first. With `preview`, nothing is booked and the tool returns what would be booked, including the price and the practice's notices. Fails with `not_enabled` until the user runs `doctolib config set agent_booking on` in a terminal, and with `login_required` if they aren't signed in. Fails with `needs_website` if the practice asks questions or requires a referral or payment; the user then has to book at the URL in the error. After `outcome_unknown`, check doctolib_appointments before trying again to avoid booking twice.",
        annotations(
            title = "Book an appointment",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = true
        ),
        output_schema = schema_for_output::<Booking>()
    )]
    async fn doctolib_book(
        &self,
        context: RequestContext<RoleServer>,
        Parameters(params): Parameters<BookParams>,
    ) -> CallToolResult {
        let mut used = Used::new();
        let result = respond(self.book(params, &mut used, &context).await, |done| {
            let start = &done.plan.start;
            if done.appointment.as_ref().is_some_and(|own| own.pending) {
                format!("requested, the practice still has to approve it: {start}")
            } else if done.booked {
                format!("booked: {start}")
            } else {
                format!("preview, nothing was booked: {start}")
            }
        });
        self.note(&used, result)
    }

    #[tool(
        title = "Cancel an appointment",
        description = "Cancels an upcoming appointment in the user's Doctolib account. This can't be undone, and the slot may be taken by someone else right away. Untested in France and Italy. Get the ID from doctolib_appointments. With `preview`, nothing is canceled and the tool returns the appointment and whether it's so close that the practice may charge a fee. Fails with `not_enabled` until the user runs `doctolib config set agent_booking on` in a terminal, and with `login_required` if they aren't signed in. After `outcome_unknown`, check doctolib_appointments.",
        annotations(
            title = "Cancel an appointment",
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = false,
            open_world_hint = true
        ),
        output_schema = schema_for_output::<Cancellation>()
    )]
    async fn doctolib_cancel(
        &self,
        context: RequestContext<RoleServer>,
        Parameters(params): Parameters<CancelParams>,
    ) -> CallToolResult {
        respond(self.cancel(params, &context).await, |done| {
            let start = &done.appointment.start;
            if done.canceled {
                format!("canceled: {start}")
            } else {
                format!("preview, nothing was canceled: {start}")
            }
        })
    }
}
