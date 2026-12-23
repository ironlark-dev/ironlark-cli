use semver::VersionReq;

use crate::record::{BlockState, Record};
use crate::{ContentFolder, FetchEvent, FetchPlan, ModId};

/// A need of a version in place that the content folder does not meet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingNeed {
    /// The mod whose version has the need.
    pub mod_id: ModId,
    /// The mod it needs.
    pub needs: ModId,
    /// The versions of it that would meet the need.
    pub version_range: VersionReq,
}

impl FetchPlan<'_> {
    /// Each need met by a version the record places in its range, or by a folder no fetch placed; the rest are reported.
    pub(crate) fn missing_needs(
        &self,
        folder: &ContentFolder,
        record: &Record,
    ) -> Vec<MissingNeed> {
        let mut missing = Vec::new();
        for planned in self.versions() {
            for need in &planned.needs {
                let met = match record.block(&need.mod_id).map(|block| &block.state) {
                    Some(BlockState::Placed(held)) => held.version.meets(&need.version_range),
                    Some(BlockState::Placing { .. } | BlockState::Removing(_)) => false,
                    None => folder.in_workshop(&need.mod_id).is_dir(),
                };
                if met {
                    continue;
                }
                self.fetcher()
                    .calls()
                    .events
                    .report(FetchEvent::NeedNotHere {
                        mod_id: planned.mod_id.clone(),
                        needs: need.mod_id.clone(),
                        version_range: need.version_range.clone(),
                    });
                missing.push(MissingNeed {
                    mod_id: planned.mod_id.clone(),
                    needs: need.mod_id.clone(),
                    version_range: need.version_range.clone(),
                });
            }
        }
        missing
    }
}
