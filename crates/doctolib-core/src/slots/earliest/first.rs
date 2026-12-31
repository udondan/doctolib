//! Finds the first available slot in a set of calendars.

use jiff::Timestamp;
use jiff::civil::Date;

use super::super::{Calendars, Day, Free, MIN_DAYS, WINDOW, day_of, instant};
use crate::{Client, Error, Hours};

/// The search period. The last day only matters when filtering by hours.
pub(super) struct Look {
    pub(super) from: Date,
    pub(super) until: Date,
    /// Deadline from the user's query.
    pub(super) end: Option<Timestamp>,
}

impl Client {
    /// Finds the first available slot in these calendars.
    pub(super) async fn first(
        &self,
        calendars: &Calendars<'_>,
        look: &Look,
        hours: &Hours,
    ) -> Result<Option<Free>, Error> {
        let later = |time: String| Free {
            time,
            substitute: None,
            request: false,
        };
        // The next slot may be long after the deadline.
        let late = |time: &str| {
            let end = look.end;
            end.is_some_and(|end| instant(time).is_ok_and(|time| time > end))
        };
        if hours.any() {
            let answer = self.availabilities(calendars, look.from, MIN_DAYS).await?;
            let free = answer.availabilities.into_iter().flat_map(Day::free);
            let (requests, mut slots): (Vec<_>, Vec<_>) = free.partition(|free| free.request);
            let first = slots.drain(..).next();
            // Prefer slots that can be booked over those that must be
            // requested.
            let first = first.or_else(|| answer.next_slot.map(later));
            let first = first.filter(|free| !late(&free.time));
            let first = first.or_else(|| requests.into_iter().next());
            // There may be a slot on request later on, which Doctolib doesn't
            // mention here.
            if first.is_some() || !calendars.on_request {
                return Ok(first);
            }
        }
        let mut start = look.from;
        // Only used if nothing can be booked within the whole period.
        let mut requested = None;
        while start < look.until {
            let left = start.until(look.until).map_or(0, |left| left.get_days());
            let days = WINDOW.min(u32::try_from(left).unwrap_or(0));
            let end = start.saturating_add(jiff::Span::new().days(days));
            let window = self.windows(calendars, start, days).await?;
            let (empty, next) = (window.free.is_empty(), window.next);
            let found = window.free.into_iter().chain(next.clone().map(later));
            // The next slot may be past the last day.
            let soon = |time: &str| day_of(time).is_none_or(|day| day < look.until);
            let soon = |time: &str| soon(time) && !late(time);
            let fits = |free: &Free| hours.fit(&free.time) && soon(&free.time);
            let (requests, bookable): (Vec<_>, Vec<_>) =
                found.filter(fits).partition(|free| free.request);
            if let Some(free) = bookable.into_iter().next() {
                return Ok(Some(free));
            }
            requested = requested.or_else(|| requests.into_iter().next());
            // There is nothing before the next slot, so skip ahead.
            let day = next
                .as_deref()
                .and_then(day_of)
                .filter(|_| empty && !calendars.on_request);
            start = day.map_or(end, |day| day.max(end));
            if window.not_yet_open {
                break;
            }
        }
        Ok(requested)
    }
}
