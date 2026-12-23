//! Fetching NWS storm-based warnings for `darxen-render --live-warnings`
//! (the NWS API), and for archive replays (IEM).
//! (The app fetches with its own HTTP client: see
//! `app/lib/src/warning_feed.dart`.)

use std::time::Duration;

use chrono::{DateTime, Utc};
use darxen_core::warnings::{self, Warning};
use ureq::{Agent, config::Config};

use crate::FetchError;

/// What the NWS API asks clients to send: the application and a way to
/// reach its maintainers (the project page, not a person).
pub const USER_AGENT: &str = concat!("Darxen/", env!("CARGO_PKG_VERSION"), " (+https://github.com/darxen/darxen)");

/// A guard against a server that never stops paging.
const MAX_PAGES: usize = 20;
const MAX_BODY_BYTES: u64 = 16 << 20;

fn agent() -> Agent {
    Config::builder()
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(30)))
        .user_agent(USER_AGENT)
        .build()
        .into()
}

/// Every in-scope warning message the NWS API has sent between `start` and
/// `end`, following its pagination.
pub fn fetch_warning_history(start: DateTime<Utc>, end: DateTime<Utc>) -> Result<Vec<Warning>, FetchError> {
    let agent = agent();
    let mut url = Some(warnings::nws_history_url(start, end));
    let mut messages = Vec::new();
    for _ in 0..MAX_PAGES {
        let Some(page) = url.take() else { break };
        let failed = |message: String| FetchError::Remote { op: "GET", message: format!("{page}: {message}") };
        let _span = darxen_perf::span("net", "GET").with("via", "nws-api").with("url", &page);
        let mut response =
            agent.get(&page).header("Accept", "application/geo+json").call().map_err(|e| failed(e.to_string()))?;
        let status = response.status().as_u16();
        if status != 200 {
            return Err(failed(format!("HTTP {status}")));
        }
        let body = response
            .body_mut()
            .with_config()
            .limit(MAX_BODY_BYTES)
            .read_to_string()
            .map_err(|e| failed(e.to_string()))?;
        let (warnings, next) = warnings::parse_nws_alerts(&body).map_err(|e| failed(e.to_string()))?;
        messages.extend(warnings);
        url = next;
    }
    Ok(messages)
}

/// The storm-based warnings IEM has in effect at each of `times`: for past
/// events, which the NWS API keeps only about a week of (an archive replay).
pub fn fetch_iem_warnings(times: &[DateTime<Utc>]) -> Result<Vec<Warning>, FetchError> {
    let agent = agent();
    let mut messages = Vec::new();
    for &t in times {
        let url = warnings::iem_sbw_url(t);
        let failed = |message: String| FetchError::Remote { op: "GET", message: format!("{url}: {message}") };
        let _span = darxen_perf::span("net", "GET").with("via", "iem").with("url", &url);
        let mut response = agent.get(&url).call().map_err(|e| failed(e.to_string()))?;
        let status = response.status().as_u16();
        if status != 200 {
            return Err(failed(format!("HTTP {status}")));
        }
        let body = response
            .body_mut()
            .with_config()
            .limit(MAX_BODY_BYTES)
            .read_to_string()
            .map_err(|e| failed(e.to_string()))?;
        messages.extend(warnings::parse_iem_sbw(&body).map_err(|e| failed(e.to_string()))?);
    }
    Ok(messages)
}
