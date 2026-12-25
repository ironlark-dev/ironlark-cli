use std::collections::{BTreeSet, HashSet};
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

use ironlark_mod_files::FileList;
use semver::VersionReq;

use crate::durable::DurablePath;
use crate::held::Held;
use crate::plan::PlannedVersion;
use crate::wire::AnsweredItem;
use crate::wire::READY;
use crate::{
    AddressReader, Cache, ContentFolder, FetchError, FetchEvent, FetchEvents, FetchPlan, ItemCode,
    ModId, Need, Offering, PlacedVersion, PlanItem, PlanRequest, Platform, ReadAddress,
    ReadyVersion, Stop, Wanted,
};

const UNAVAILABLE: &str = "unavailable";
const CONTENT_KIND_NOT_ALLOWED: &str = "content_kind_not_allowed";

/// The caller's three halves of the network: the platform's routes, the reads, and where facts go.
#[derive(Clone, Copy)]
pub struct Calls<'a> {
    /// The platform's two routes.
    pub platform: &'a dyn Platform,
    /// Reads behind read addresses.
    pub reader: &'a dyn AddressReader,
    /// Where each fact of the fetch is reported.
    pub events: &'a dyn FetchEvents,
}

/// How a fetch runs: files read at once, and how often progress is reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FetchOptions {
    /// Files read at the same time.
    pub files_at_once: NonZeroUsize,
    /// The shortest time between two `Progress` events.
    pub progress_every: Duration,
}

pub struct ReadyAnswer {
    mod_id: ModId,
    ready: ReadyVersion,
    list_address: ReadAddress,
}

/// Plans fetches over one cache; made by `Cache::fetcher`.
pub struct Fetcher<'a> {
    cache: &'a Cache,
    calls: Calls<'a>,
    options: FetchOptions,
}

impl<'a> Fetcher<'a> {
    pub(crate) const fn new(cache: &'a Cache, calls: Calls<'a>, options: FetchOptions) -> Self {
        Self {
            cache,
            calls,
            options,
        }
    }

    /// The plan for a content folder: a wanted mod whose folder no fetch placed is refused before any call, and each
    /// version the folder holds is kept when no number is asked; then the plan as `plan` makes it.
    ///
    /// # Errors
    /// `FolderNotPlaced` for a folder no fetch placed, else as `plan`.
    pub fn plan_into(
        &self,
        folder: &ContentFolder,
        wanted: &[Wanted],
    ) -> Result<FetchPlan<'_>, FetchError> {
        folder.refuse_unplaced(wanted)?;
        self.plan_keeping(wanted, &folder.placed_versions_of(wanted))
    }

    /// One plan request, then each file list not in the cache, read and proven, `files_at_once` at a time.
    ///
    /// # Errors
    /// `AskedTwice` for a mod asked twice, `Call` for a refused call, `AnswerMismatch` for an answer that does not
    /// answer what was asked, `ListDiffers` for a list that is not the bytes it names.
    pub fn plan(&self, wanted: &[Wanted]) -> Result<FetchPlan<'_>, FetchError> {
        self.plan_keeping(wanted, &[])
    }

    fn plan_keeping(
        &self,
        wanted: &[Wanted],
        placed: &[PlacedVersion],
    ) -> Result<FetchPlan<'_>, FetchError> {
        let mut asked = HashSet::with_capacity(wanted.len());
        if let Some(twice) = wanted.iter().find(|one| !asked.insert(&one.mod_id)) {
            return Err(FetchError::AskedTwice {
                mod_id: twice.mod_id.clone(),
            });
        }
        let mut kept = HashSet::with_capacity(placed.len());
        let request = PlanRequest {
            wanted,
            placed: placed
                .iter()
                .filter(|one| asked.contains(&one.mod_id) && kept.insert(&one.mod_id))
                .collect(),
        };
        let answer = self
            .calls
            .platform
            .plan(&request)
            .map_err(FetchError::Call)?;
        if answer.items.len() != wanted.len() {
            return Err(FetchError::AnswerMismatch);
        }
        let mut items = Vec::with_capacity(wanted.len());
        let mut ready = Vec::new();
        for (asked, item) in wanted.iter().zip(answer.items) {
            if item.wanted.mod_id != asked.mod_id {
                return Err(FetchError::AnswerMismatch);
            }
            let code = if item.code == READY {
                let answered = Self::ready(asked, item)?;
                self.announce(asked, &answered.ready);
                let code = ItemCode::Ready(answered.ready.clone());
                ready.push(answered);
                code
            } else if item.code == UNAVAILABLE {
                ItemCode::Unavailable
            } else if item.code == CONTENT_KIND_NOT_ALLOWED {
                let version = item.version.ok_or(FetchError::AnswerMismatch)?;
                let content_kinds = item.content_kinds.ok_or(FetchError::AnswerMismatch)?;
                self.calls.events.report(FetchEvent::ContentKindNotAllowed {
                    mod_id: asked.mod_id.clone(),
                    version,
                    content_kinds: content_kinds.clone(),
                });
                ItemCode::ContentKindNotAllowed { content_kinds }
            } else {
                ItemCode::Other(item.code)
            };
            items.push(PlanItem {
                wanted: asked.clone(),
                code,
            });
        }
        let lists = self.lists_of(&ready)?;
        let versions = ready
            .into_iter()
            .zip(lists)
            .map(|(answered, list)| PlannedVersion {
                mod_id: answered.mod_id,
                version: answered.ready.version,
                list_hash: answered.ready.list_hash,
                list,
                needs: answered.ready.needs,
            })
            .collect();
        let most = usize::try_from(answer.hashes_per_address_request).unwrap_or(usize::MAX);
        let batch = most
            .min(self.options.files_at_once.get().saturating_mul(4))
            .max(1);
        Ok(FetchPlan::new(self, items, versions, batch))
    }

    /// Each ready version's file list, from the cache when it proves there, the rest read `files_at_once` at a time;
    /// the folders the read lists were stored in are synced once.
    fn lists_of(&self, ready: &[ReadyAnswer]) -> Result<Vec<FileList>, FetchError> {
        let held = ready
            .iter()
            .map(|answered| self.cache.cached_list(&answered.ready.list_hash))
            .collect::<Result<Vec<_>, _>>()?;
        let lacking: Vec<&ReadyAnswer> = ready
            .iter()
            .zip(&held)
            .filter_map(|(answered, list)| list.is_none().then_some(answered))
            .collect();
        let read = self.read_lists(&lacking)?;
        let mut read = read.into_iter();
        held.into_iter()
            .map(|list| {
                list.or_else(|| read.next())
                    .ok_or(FetchError::AnswerMismatch)
            })
            .collect()
    }
    /// Reads, proves and caches each lacking list, `files_at_once` at a time; the first failure stops the rest.
    fn read_lists(&self, lacking: &[&ReadyAnswer]) -> Result<Vec<FileList>, FetchError> {
        if lacking.is_empty() {
            return Ok(Vec::new());
        }
        let next = AtomicUsize::new(0);
        let failed = Stop::new();
        let slots: Vec<Mutex<Option<FileList>>> =
            lacking.iter().map(|_| Mutex::new(None)).collect();
        let readers = self.options.files_at_once.get().min(lacking.len());
        let outcome = thread::scope(|scope| {
            let workers: Vec<_> = (0..readers)
                .map(|_| {
                    scope.spawn(|| {
                        loop {
                            failed.check()?;
                            let index = next.fetch_add(1, Ordering::Relaxed);
                            let Some(answered) = lacking.get(index) else {
                                return Ok(());
                            };
                            let Some(slot) = slots.get(index) else {
                                return Ok(());
                            };
                            let read =
                                self.file_list(&answered.ready.list_hash, &answered.list_address);
                            if read.is_err() {
                                failed.request();
                            }
                            *slot.held()? = Some(read?);
                        }
                    })
                })
                .collect();
            workers
                .into_iter()
                .map(|worker| {
                    worker
                        .join()
                        .unwrap_or_else(|_| Err(FetchError::poisoned()))
                })
                .reduce(Result::and)
                .unwrap_or(Ok(()))
        });
        outcome?;
        let shards: BTreeSet<PathBuf> = lacking
            .iter()
            .filter_map(|answered| {
                self.cache
                    .blob_path(&answered.ready.list_hash)
                    .parent()
                    .map(Path::to_path_buf)
            })
            .collect();
        shards
            .iter()
            .try_for_each(|shard| DurablePath::new(shard).sync_as_folder())?;
        slots
            .into_iter()
            .map(|slot| {
                slot.into_inner()
                    .map_err(|_| FetchError::poisoned())?
                    .ok_or(FetchError::AnswerMismatch)
            })
            .collect()
    }

    /// A `ready` item with every field the route names; anything less does not answer the request.
    fn ready(asked: &Wanted, item: AnsweredItem) -> Result<ReadyAnswer, FetchError> {
        let mismatch = || FetchError::AnswerMismatch;
        let version = item.version.ok_or_else(mismatch)?;
        if asked
            .version
            .as_ref()
            .is_some_and(|number| *number != version)
        {
            return Err(mismatch());
        }
        Ok(ReadyAnswer {
            mod_id: asked.mod_id.clone(),
            ready: ReadyVersion {
                version,
                list_hash: item.list_hash.ok_or_else(mismatch)?,
                total_bytes: item.total_bytes.ok_or_else(mismatch)?,
                content_kinds: item.content_kinds.ok_or_else(mismatch)?,
                offering: Offering::of(item.offering.ok_or_else(mismatch)?),
                needs: item
                    .needs
                    .ok_or_else(mismatch)?
                    .into_iter()
                    .map(|need| {
                        Ok(Need {
                            mod_id: need.mod_id,
                            version_range: VersionReq::parse(&need.version_range)
                                .map_err(|_| mismatch())?,
                        })
                    })
                    .collect::<Result<_, FetchError>>()?,
            },
            list_address: item.list_address.ok_or_else(mismatch)?,
        })
    }

    fn announce(&self, asked: &Wanted, ready: &ReadyVersion) {
        if asked.version.is_none() {
            self.calls.events.report(FetchEvent::Taking {
                mod_id: asked.mod_id.clone(),
                version: ready.version.clone(),
            });
        }
        if ready.offering != Offering::Offered {
            self.calls.events.report(FetchEvent::NotOffered {
                mod_id: asked.mod_id.clone(),
                version: ready.version.clone(),
            });
        }
    }

    pub(crate) const fn cache(&self) -> &Cache {
        self.cache
    }

    pub(crate) const fn calls(&self) -> Calls<'a> {
        self.calls
    }

    pub(crate) const fn options(&self) -> FetchOptions {
        self.options
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::fs;

    use ironlark_mod_files::ContentHash;

    use super::*;
    use crate::lists::LIST_BYTES_MAX;
    use crate::stand_in::{Heard, Places, Published, StandIn, TestFile, fetch, file, options};
    use crate::{Calls, ContentKind};

    fn echo() -> Result<Published, Box<dyn Error>> {
        Published::new(
            "mirren:echo",
            "0.1.4",
            vec![
                file("mod.toml", "[mod]\n"),
                file("echo_server.wasm", "server"),
            ],
        )
    }

    fn planned(
        places: &Places,
        stand_in: &StandIn,
        asked: &[&str],
        heard: &Heard,
    ) -> Result<Vec<PlanItem>, FetchError> {
        let cache = places.cache()?;
        let calls = Calls {
            platform: stand_in,
            reader: stand_in,
            events: heard,
        };
        let fetcher = cache.fetcher(calls, options());
        let wanted = asked
            .iter()
            .map(|text| Wanted::parse(text))
            .collect::<Result<Vec<_>, _>>()?;
        fetcher.plan(&wanted).map(|plan| plan.items().to_vec())
    }

    #[test]
    fn an_unknown_item_code_is_unavailable_and_nothing_is_placed() -> Result<(), Box<dyn Error>> {
        let places = Places::new()?;
        let stand_in = StandIn::new(vec![echo()?]);
        stand_in
            .faults()?
            .item_code
            .insert("mirren:echo".to_string(), "held_for_review".to_string());
        let heard = Heard::default();
        let outcome = fetch(&places, &stand_in, &["mirren:echo", "mirren:gone"], &heard);
        assert!(
            matches!(outcome, Err(FetchError::Unavailable)),
            "{outcome:?}"
        );
        let unavailable = heard
            .events()?
            .iter()
            .filter(|event| matches!(event, FetchEvent::Unavailable { .. }))
            .count();
        assert_eq!(unavailable, 2);
        assert_eq!(stand_in.file_reads()?, 0);
        Ok(())
    }

    #[test]
    fn a_ready_version_carries_its_content_kinds_and_an_unknown_kind_is_kept_as_its_word()
    -> Result<(), Box<dyn Error>> {
        let places = Places::new()?;
        let stand_in = StandIn::new(vec![echo()?]);
        stand_in.faults()?.content_kinds.insert(
            "mirren:echo".to_string(),
            vec![ContentKind::new("adult"), ContentKind::new("violence")],
        );
        let items = planned(&places, &stand_in, &["mirren:echo"], &Heard::default())?;
        let [
            PlanItem {
                code: ItemCode::Ready(ready),
                ..
            },
        ] = items.as_slice()
        else {
            return Err(format!("{items:?}").into());
        };
        let words: Vec<&str> = ready
            .content_kinds
            .iter()
            .map(ContentKind::as_str)
            .collect();
        assert_eq!(words, ["adult", "violence"]);
        Ok(())
    }

    #[test]
    fn a_version_with_a_content_kind_the_account_does_not_allow_is_reported_and_not_fetched()
    -> Result<(), Box<dyn Error>> {
        let places = Places::new()?;
        let stand_in = StandIn::new(vec![echo()?]);
        stand_in.faults()?.item_code.insert(
            "mirren:echo".to_string(),
            "content_kind_not_allowed".to_string(),
        );
        stand_in
            .faults()?
            .content_kinds
            .insert("mirren:echo".to_string(), vec![ContentKind::new("adult")]);
        let heard = Heard::default();
        let items = planned(&places, &stand_in, &["mirren:echo"], &heard)?;
        assert!(matches!(
            items.as_slice(),
            [PlanItem { code: ItemCode::ContentKindNotAllowed { content_kinds }, .. }] if content_kinds == &[ContentKind::new("adult")]
        ));
        assert!(heard.events()?.iter().any(|event| matches!(event, FetchEvent::ContentKindNotAllowed { version, .. } if version.to_string() == "0.1.4")));
        let outcome = fetch(&places, &stand_in, &["mirren:echo"], &Heard::default());
        assert!(
            matches!(outcome, Err(FetchError::Unavailable)),
            "{outcome:?}"
        );
        assert_eq!(stand_in.file_reads()?, 0);
        Ok(())
    }

    #[test]
    fn an_answer_for_another_mod_does_not_match() -> Result<(), Box<dyn Error>> {
        let places = Places::new()?;
        let stand_in = StandIn::new(vec![echo()?]);
        stand_in.faults()?.wrong_mod_id = true;
        assert!(matches!(
            planned(&places, &stand_in, &["mirren:echo"], &Heard::default()),
            Err(FetchError::AnswerMismatch)
        ));
        Ok(())
    }

    #[test]
    fn a_need_whose_range_does_not_parse_does_not_match() -> Result<(), Box<dyn Error>> {
        let places = Places::new()?;
        let stand_in = StandIn::new(vec![echo()?.needing("ironlark:std", "^0.1")]);
        stand_in.faults()?.range = Some("not a range".to_string());
        assert!(matches!(
            planned(&places, &stand_in, &["mirren:echo"], &Heard::default()),
            Err(FetchError::AnswerMismatch)
        ));
        Ok(())
    }

    #[test]
    fn a_mod_asked_twice_is_refused_before_a_call() -> Result<(), Box<dyn Error>> {
        let places = Places::new()?;
        let stand_in = StandIn::new(vec![echo()?]);
        let refused = planned(
            &places,
            &stand_in,
            &["mirren:echo", "mirren:echo@0.1.4"],
            &Heard::default(),
        );
        assert!(
            matches!(refused, Err(FetchError::AskedTwice { mod_id }) if mod_id.to_string() == "mirren:echo")
        );
        assert_eq!(stand_in.plans.load(std::sync::atomic::Ordering::SeqCst), 0);
        Ok(())
    }

    #[test]
    fn a_version_taken_and_a_version_not_offered_are_reported() -> Result<(), Box<dyn Error>> {
        let places = Places::new()?;
        let stand_in = StandIn::new(vec![echo()?]);
        stand_in.faults()?.offering = Some("stopped".to_string());
        let heard = Heard::default();
        let items = planned(&places, &stand_in, &["mirren:echo"], &heard)?;
        assert!(matches!(
            items.as_slice(),
            [PlanItem { code: ItemCode::Ready(ReadyVersion { offering: Offering::Other(word), .. }), .. }] if word == "stopped"
        ));
        let events = heard.events()?;
        assert!(events.iter().any(|event| matches!(event, FetchEvent::Taking { version, .. } if version.to_string() == "0.1.4")));
        assert!(
            events
                .iter()
                .any(|event| matches!(event, FetchEvent::NotOffered { .. }))
        );
        Ok(())
    }

    #[test]
    fn the_lists_of_several_versions_are_all_read_and_cached() -> Result<(), Box<dyn Error>> {
        let places = Places::new()?;
        let names = ["a", "b", "c", "d", "e", "f"];
        let published = names
            .iter()
            .map(|name| {
                Published::new(
                    &format!("mirren:{name}"),
                    "1.0.0",
                    vec![file("mod.toml", name)],
                )
            })
            .collect::<Result<Vec<_>, _>>()?;
        let stand_in = StandIn::new(published.clone());
        let asked: Vec<String> = names.iter().map(|name| format!("mirren:{name}")).collect();
        let asked: Vec<&str> = asked.iter().map(String::as_str).collect();
        planned(&places, &stand_in, &asked, &Heard::default())?;
        let cache = places.cache()?;
        for one in &published {
            assert!(cache.blob_path(&one.list_hash).is_file());
        }
        assert_eq!(stand_in.reads()?.len(), names.len());
        Ok(())
    }

    #[test]
    fn a_list_that_does_not_hash_to_its_name_or_is_too_long_differs() -> Result<(), Box<dyn Error>>
    {
        let places = Places::new()?;
        let published = echo()?;
        let stand_in = StandIn::new(vec![published.clone()]);
        stand_in
            .faults()?
            .wrong_bytes
            .insert(published.list_hash, 2);
        assert!(matches!(
            planned(&places, &stand_in, &["mirren:echo"], &Heard::default()),
            Err(FetchError::ListDiffers { .. })
        ));

        let long = vec![b'x'; usize::try_from(LIST_BYTES_MAX)? + 1];
        let stand_in = StandIn::new(vec![Published::with_list(
            "mirren:long",
            "1.0.0",
            long,
            Vec::new(),
        )?]);
        assert!(matches!(
            planned(&places, &stand_in, &["mirren:long"], &Heard::default()),
            Err(FetchError::ListDiffers { .. })
        ));
        Ok(())
    }

    #[test]
    fn a_cached_list_longer_than_any_list_is_deleted_unread() -> Result<(), Box<dyn Error>> {
        let places = Places::new()?;
        let cache = places.cache()?;
        let hash = ContentHash::of(b"a list");
        let blob = cache.blob_path(&hash);
        if let Some(shard) = blob.parent() {
            fs::create_dir_all(shard)?;
        }
        fs::File::create(&blob)?.set_len(LIST_BYTES_MAX + 1)?;
        assert!(cache.cached_list(&hash)?.is_none());
        assert!(!blob.exists());
        Ok(())
    }

    #[test]
    fn a_list_path_that_climbs_out_never_reaches_the_disk() -> Result<(), Box<dyn Error>> {
        let places = Places::new()?;
        let escaping = TestFile {
            path: "x.glb",
            bytes: b"escaped".to_vec(),
        };
        let list = format!(
            "ironlark-file-list 1\n{} 7 ../outside.glb\n",
            ContentHash::of(b"escaped")
        );
        let stand_in = StandIn::new(vec![Published::with_list(
            "mirren:climb",
            "1.0.0",
            list.into_bytes(),
            vec![escaping],
        )?]);
        let outcome = fetch(&places, &stand_in, &["mirren:climb"], &Heard::default());
        assert!(
            matches!(outcome, Err(FetchError::ListDiffers { .. })),
            "{outcome:?}"
        );
        assert!(!places.folder.join("outside.glb").exists());
        assert!(
            fs::read_dir(places.folder.join("workshop"))?
                .next()
                .is_none()
        );
        Ok(())
    }
}
