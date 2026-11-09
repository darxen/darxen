use anyhow::Error;
use async_trait::async_trait;
use chrono::{DateTime, Utc};

mod backend;

#[derive(Debug)]
pub struct Client<D> {
    provider: D,
}

impl Client<backend::html::Client> {
    pub fn new_https() -> Self {
        Self::new(backend::html::Client::new())
    }
}

impl<D: DataSource> Client<D> {
    pub fn new(provider: D) -> Self {
        Self { provider }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SourceId {
    product: String, // DC.p19r0
    site: String,    // SI.klot
}

pub type FileTime = DateTime<Utc>;

#[derive(Debug, Copy, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Seq(u16);

impl Seq {
    fn iter_rev(start: u16, max: u16) -> impl Iterator<Item = Self> {
        // Or, more directly:
        //(0..=start).rev().chain((start + 1..=max).rev()).map(Seq)

        (0..=max)
            .rev()
            .cycle()
            .map(Seq)
            .skip((max - start).into())
            .take((max + 1).into())
    }
}

#[derive(Debug)]
pub struct Listing {
    latest: Seq,
    max: Seq,
    latest_time: FileTime,
    earliest_time: FileTime,
}

impl Listing {
    /// Iterate over the sequence numbers from most newest to oldest.
    pub fn iter_rev(&self) -> impl Iterator<Item = Seq> {
        let start = self.latest.0;
        let max = self.max.0;

        Seq::iter_rev(start, max)
    }
}

#[async_trait]
pub trait DataSource {
    async fn list(&mut self, source: &SourceId) -> Result<Listing, Error>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iter_rev() {
        assert_eq!(
            Seq::iter_rev(2, 5).collect::<Vec<Seq>>(),
            vec![2, 1, 0, 5, 4, 3]
                .into_iter()
                .map(Seq)
                .collect::<Vec<Seq>>()
        );
    }
}
