//! The tools that change appointments, once the user allows it.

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

/// The input of `doctolib_book`.
#[derive(Debug, Deserialize, JsonSchema)]
struct BookParams {
    /// The `url` of the profile. With `pid` in it, only that practice counts.
    url: String,
    /// The time, from `doctolib_slots` or `doctolib_earliest`, or like
    /// `2027-01-31 09:00`.
    time: String,
    /// The kind of appointment: its number or a part of its name. Not needed
    /// if there is only one.
    reason: Option<String>,
    /// The insurance of the patient: `public` (gesetzlich) or `private`
    /// (privat). Default: the one in the settings of the user, else in their
    /// account.
    insurance: Option<Insurance>,
    /// Whether the patient has been to this practice before. Default: false.
    #[serde(default)]
    known: bool,
    /// Whom it is for: a person in the account, like `Mia`. Default: the user.
    person: Option<String>,
    /// The address of the patient, like `Musterweg 1, 12345 Musterstadt`. Only
    /// needed after the tool failed with `address_missing`.
    address: Option<String>,
    /// Reserves the time only for a moment, shows what would be booked, and
    /// books nothing. Default: false.
    #[serde(default)]
    preview: bool,
}

/// What `doctolib_book` did.
#[derive(Debug, Serialize, JsonSchema)]
struct Booking {
    /// Whether it is booked. False for a preview.
    booked: bool,
    /// The new appointment, with the id to cancel it.
    appointment: Option<OwnAppointment>,
    /// What was asked for, with the price and the notices of the practice.
    plan: BookingPlan,
}

/// The input of `doctolib_cancel`.
#[derive(Debug, Deserialize, JsonSchema)]
struct CancelParams {
    /// The `id` of the appointment from `doctolib_appointments`, or its time,
    /// like `2027-01-31 09:00`.
    appointment: String,
    /// Why, for the practice: `other`, `cannot_attend`, `not_available`,
    /// `not_needed` or `found_another`. Default: `other`.
    reason: Option<String>,
    /// A message to the practice, up to 160 characters.
    #[serde(default)]
    message: String,
    /// Shows the appointment and cancels nothing. Default: false.
    #[serde(default)]
    preview: bool,
}

/// What `doctolib_cancel` did.
#[derive(Debug, Serialize, JsonSchema)]
struct Cancellation {
    /// Whether it is canceled. False for a preview.
    canceled: bool,
    /// Whether it is in less than 48 hours, when the practice may charge a fee.
    late: bool,
    appointment: OwnAppointment,
}

/// Refuses to go on after the client canceled the call.
fn stopped(context: &RequestContext<RoleServer>) -> Result<(), Error> {
    if context.ct.is_cancelled() {
        let message = "the call was canceled, so nothing was changed";
        return Err(Error::InvalidInput(message.to_owned()));
    }
    Ok(())
}

impl Server {
    /// Whether there is a new session, since Doctolib had ended the one that
    /// the server has. Nothing was changed then, so the caller can try again.
    async fn renewed<T>(&self, result: &Result<T, Error>) -> Result<bool, Error> {
        let ended = matches!(result, Err(Error::LoginRequired));
        if ended {
            self.account.appointments(false).await?;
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
            let message = "the address must be like Musterweg 1, 12345 Musterstadt";
            Address::parse(text).ok_or_else(|| Error::InvalidInput(message.to_owned()))
        });
        let settings = &self.context.settings;
        let order = Order {
            insurance: settings.insurance(params.insurance, Country::Germany, used),
            url: params.url,
            start: params.time,
            reason: params.reason,
            known: params.known,
            person: params.person,
            address: address.transpose()?,
        };
        let client = self.client(Country::of_url(&order.url).unwrap_or_default())?;
        // Doctolib holds one reservation for each account.
        let _alone = self.changes.lock().await;
        stopped(context)?;
        let mut reserved = self.account.reserve(&client, &order).await;
        if self.renewed(&reserved).await? {
            reserved = self.account.reserve(&client, &order).await;
        }
        let reservation = reserved?;
        let plan = reservation.plan.clone();
        // From the confirmation on, it is too late to stop.
        let stop = stopped(context);
        let appointment = if params.preview || stop.is_err() {
            self.account.release().await?;
            stop?;
            None
        } else {
            Some(self.account.confirm(reservation).await?)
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
        let mut done = self.cancel_once(&params, context).await;
        if self.renewed(&done).await? {
            done = self.cancel_once(&params, context).await;
        }
        done
    }

    async fn cancel_once(
        &self,
        params: &CancelParams,
        context: &RequestContext<RoleServer>,
    ) -> Result<Cancellation, Error> {
        let mut own = self.account.appointment(&params.appointment).await?;
        if !params.preview {
            let missing = "the id of this appointment, cancel it on the website";
            let missing = Error::NotFound(missing.to_owned());
            let id = own.id.as_deref().ok_or(missing)?;
            stopped(context)?;
            let reason = params.reason.as_deref().unwrap_or(CANCEL_REASONS[0]);
            self.account.cancel(id, reason, &params.message).await?;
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
        description = "Books a free appointment on Doctolib in Germany for the user or a person in their account. This is a real appointment at a practice. Get the time from doctolib_slots or doctolib_earliest first. With `preview`, it books nothing and returns what would be booked, with the price and the notices of the practice. It fails with not_enabled until the user allows it in a terminal with `doctolib config set agent_booking on`, with login_required without a sign-in, and with needs_website if the practice has questions or wants a referral or a payment: then only the user can book, at the url in the error. After outcome_unknown, look at doctolib_appointments before you call it again, or it can book twice.",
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
            if done.booked {
                format!("booked: {start}")
            } else {
                format!("preview, nothing booked: {start}")
            }
        });
        self.note(&used, result)
    }

    #[tool(
        title = "Cancel an appointment",
        description = "Cancels an upcoming appointment of the user on Doctolib in Germany, for good: the time can be gone right after. Get the id from doctolib_appointments. With `preview`, it cancels nothing and returns the appointment, and whether it is so late that the practice may charge a fee. It fails with not_enabled until the user allows it in a terminal with `doctolib config set agent_booking on`, and with login_required without a sign-in. After outcome_unknown, look at doctolib_appointments.",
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
                format!("preview, nothing canceled: {start}")
            }
        })
    }
}
