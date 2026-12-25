#![doc = include_str!("lib.md")]
#![warn(missing_docs)]

mod addresses;
mod blob;
mod buffer;
mod cache;
mod cached_blob;
mod calls;
mod content_folder;
mod content_kind;
mod copy;
mod durable;
mod error;
mod events;
mod eviction;
mod fetcher;
mod file_syncs;
mod held;
#[cfg(test)]
mod holding_child;
mod ids;
mod lay_out;
mod lists;
mod needs;
mod placing;
mod plan;
mod proof;
mod proven;
mod reading;
mod record;
mod removing;
mod settle;
#[cfg(test)]
mod stand_in;
mod stop;
mod used;
mod wire;

pub use cache::{Cache, CacheSummary};
pub use cached_blob::{BlobAt, CachedBlob};
pub use calls::{
    AddressRead, AddressReader, CallError, FileAddress, FileAddresses, FileCalls, FileCode,
    FileToFetch, Platform, ReadAddress, ReadStart,
};
pub use content_folder::{ContentFolder, PlacedMod};
pub use content_kind::ContentKind;
pub use error::FetchError;
pub use events::{FetchEvent, FetchEvents, SettledTo};
pub use eviction::{Evicted, Eviction, EvictionEnd, KeepSet};
pub use fetcher::{Calls, FetchOptions, Fetcher};
pub use ids::{ModId, PlacedVersion, Version, Wanted};
pub use lay_out::VersionToLayOut;
pub use needs::MissingNeed;
pub use placing::{LayFile, PlaceOutcome};
pub use plan::{FetchPlan, FilesToFetch, ItemCode, Need, Offering, PlanItem, ReadyVersion};
pub use proof::Proof;
pub use semver::VersionReq;
pub use stop::Stop;
pub use used::UseRecord;
pub use wire::{AddressAnswer, AddressRequest, PlanAnswer, PlanRequest};
