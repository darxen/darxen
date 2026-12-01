//! Fetching NWS storm-based warnings for `darxen-render --live-warnings`.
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

/// Every in-scope warning message the NWS API has sent between `start` and
/// `end`, following its pagination.
pub fn fetch_warning_history(start: DateTime<Utc>, end: DateTime<Utc>) -> Result<Vec<Warning>, FetchError> {
    let agent: Agent = Config::builder()
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(30)))
        .user_agent(USER_AGENT)
        .build()
        .into();
    let mut url = Some(warnings::nws_history_url(start, end));
    let mut messages = Vec::new();
    for _ in 0..MAX_PAGES {
        let Some(page) = url.take() else { break };
        let failed = |message: String| FetchError::Remote { op: "GET", message: format!("{page}: {message}") };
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
