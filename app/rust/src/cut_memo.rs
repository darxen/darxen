//! The SAILS cut of each frame in a live window, memoized by file.

#[cfg(not(target_arch = "wasm32"))]
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use darxen_core::radar::{classify_cuts, CutKey, CutKind};
#[cfg(not(target_arch = "wasm32"))]
use darxen_core::radar::read_summary;

/// Each cached file's cut fields, read once (its first 4 KiB).
#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
pub(crate) struct CutMemo(HashMap<PathBuf, Option<CutKey>>);

#[cfg(not(target_arch = "wasm32"))]
impl CutMemo {
    /// The cut of each file in `paths` within that window, forgetting files
    /// that have left it.
    pub(crate) fn classify(&mut self, paths: &[&Path]) -> Vec<CutKind> {
        self.0.retain(|path, _| paths.contains(&path.as_path()));
        let keys: Vec<Option<CutKey>> = paths
            .iter()
            .map(|&path| {
                *self
                    .0
                    .entry(path.to_owned())
                    .or_insert_with(|| read_summary(path).ok().flatten().as_ref().map(CutKey::from))
            })
            .collect();
        classify_window(&keys)
    }
}

/// [`classify_cuts`] over the frames whose headers could be read; the rest
/// are [`CutKind::Unknown`]. Also the web watcher's classifier
/// (`api::web_live::classify_web_window`).
pub(crate) fn classify_window(keys: &[Option<CutKey>]) -> Vec<CutKind> {
    let known: Vec<CutKey> = keys.iter().flatten().copied().collect();
    let mut kinds = classify_cuts(&known).into_iter();
    keys.iter().map(|k| k.and_then(|_| kinds.next()).unwrap_or(CutKind::Unknown)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_memo_reads_each_header_once_and_follows_the_window() {
        let samples = format!("{}/../../crates/darxen_core/tests/samples", env!("CARGO_MANIFEST_DIR"));
        let base = PathBuf::from(format!("{samples}/sails-krtx-base.sn"));
        let supp = PathBuf::from(format!("{samples}/sails-krtx-supp.sn"));
        let mut memo = CutMemo::default();
        let both = memo.classify(&[&base, &supp]);
        assert_eq!(both, [CutKind::Base, CutKind::Supplemental { index: 1 }]);
        // The base scrolls out: one frame alone is unknown, and the memo
        // forgets the base.
        assert_eq!(memo.classify(&[&supp]), [CutKind::Unknown]);
        assert_eq!(memo.0.len(), 1);
        // An unreadable file is unknown without disturbing the rest.
        let missing = PathBuf::from("/nonexistent/x.sn");
        let kinds = memo.classify(&[&base, &missing, &supp]);
        assert_eq!(kinds, [CutKind::Base, CutKind::Unknown, CutKind::Supplemental { index: 1 }]);
    }
}
