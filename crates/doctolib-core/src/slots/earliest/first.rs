//! The first free time in some calendars.

use jiff::Timestamp;
use jiff::civil::Date;

use super::super::{Calendars, Day, Free, MIN_DAYS, WINDOW, day_of, instant};
use crate::{Client, Error, Hours};

/// The days on which to look for a first appointment. The last one matters only
/// for hours.
pub(super) struct Look {
    pub(super) from: Date,
    pub(super) until: Date,
    /// When the time that the user gave ends.
    pub(super) end: Option<Timestamp>,
}

impl Client {
    /// The first free time in some calendars.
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
        // The next one can be long after the end.
        let late = |time: &str| {
            let end = look.end;
            end.is_some_and(|end| instant(time).is_ok_and(|time| time > end))
        };
        if hours.any() {
            let answer = self.availabilities(calendars, look.from, MIN_DAYS).await?;
            let free = answer.availabilities.into_iter().flat_map(Day::free);
            let (requests, mut slots): (Vec<_>, Vec<_>) = free.partition(|free| free.request);
            let first = slots.drain(..).next();
            // What can be booked goes before what can only be requested.
            let first = first.or_else(|| answer.next_slot.map(later));
            let first = first.filter(|free| !late(&free.time));
            let first = first.or_else(|| requests.into_iter().next());
            // There can be a request after these days, which nothing names.
            if first.is_some() || !calendars.on_request {
                return Ok(first);
            }
        }
        let mut start = look.from;
        // Shown only if nothing can be booked until the end.
        let mut requested = None;
        while start < look.until {
            let left = start.until(look.until).map_or(0, |left| left.get_days());
            let days = WINDOW.min(u32::try_from(left).unwrap_or(0));
            let end = start.saturating_add(jiff::Span::new().days(days));
            let window = self.windows(calendars, start, days).await?;
            let (empty, next) = (window.free.is_empty(), window.next);
            let found = window.free.into_iter().chain(next.clone().map(later));
            // The next one can be after the last day.
            let soon = |time: &str| day_of(time).is_none_or(|day| day < look.until);
            let soon = |time: &str| soon(time) && !late(time);
            let fits = |free: &Free| hours.fit(&free.time) && soon(&free.time);
            let (requests, bookable): (Vec<_>, Vec<_>) =
                found.filter(fits).partition(|free| free.request);
            if let Some(free) = bookable.into_iter().next() {
                return Ok(Some(free));
            }
            requested = requested.or_else(|| requests.into_iter().next());
            // The days until the next time are empty.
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
