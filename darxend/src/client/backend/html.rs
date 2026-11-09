use crate::client::*;
use anyhow::{anyhow, Error};
use chrono::DateTime;
use hyper::{client::HttpConnector, Body};
use hyper_rustls::HttpsConnector;
use scraper::{ElementRef, Html, Selector};
use std::collections::HashMap;

type HyperClient = hyper::Client<HttpsConnector<HttpConnector>>;

#[derive(Debug)]
pub struct Client {
    client: HyperClient,

    listing_tags: HashMap<SourceId, String>,
}

impl Client {
    pub fn new() -> Self {
        let connector = HttpsConnector::with_native_roots();
        let client = hyper::Client::builder()
            .pool_idle_timeout(std::time::Duration::from_secs(5 * 60))
            .pool_max_idle_per_host(20)
            .build::<_, Body>(connector);
        Self {
            client,
            listing_tags: HashMap::new(),
        }
    }
}

#[async_trait::async_trait]
impl DataSource for Client {
    async fn list(&mut self, source: &SourceId) -> Result<Listing, Error> {
        let uri = format!(
            "https://tgftp.nws.noaa.gov/SL.us008001/DF.of/DC.radar/{}/{}/",
            source.product, source.site
        );

        let req = hyper::Request::builder().uri(uri).body(Body::empty())?;

        // TODO add timeouts
        let resp = self.client.request(req).await?;

        match resp.headers().get(hyper::header::ETAG).to_owned() {
            None => {
                self.listing_tags.remove(source);
            }
            Some(tag) => {
                let tag = tag.to_str()?.to_owned();
                self.listing_tags.insert(source.to_owned(), tag);
            }
        }

        let body = hyper::body::to_bytes(resp.into_body()).await?.to_vec();
        let body = String::from_utf8(body)?;

        let full_listing = parser::parse_listing(&body)?;

        Ok(full_listing.listing)
    }
}

#[derive(Debug)]
struct Entry {
    seq: Seq,
    time: FileTime,
}

#[derive(Debug)]
struct FullListing {
    entries: Vec<Entry>,
    listing: Listing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FileId {
    Seq(Seq),
    Last,
}

mod parser;
