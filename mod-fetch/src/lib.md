Fetching published mods: a plan of which versions to take, the cache of files by their hash,
and placing versions into a content folder, every file proven against its hash before it is trusted.
A blob is one cached file, named by the hash of its bytes; mod files, file lists and build files share
one cache of blobs. The network sits behind four traits the caller supplies: [`Platform`],
[`AddressReader`], [`FetchEvents`], and [`FileAddresses`] for files fetched by hash alone, as a build's.

Locks are taken in one order everywhere: `cache.lock` first; then a content folder's lock; then
`records.lock` or one blob's partial file lock, never two of those at once. A caller holding a later
lock waits for no earlier one, and [`Cache::evict`], which takes `cache.lock` alone after its shared
hold, does so only without waiting.

The command-line tool fetches into a content folder:

```no_run
# use std::num::NonZeroUsize;
# use std::path::Path;
# use std::time::Duration;
# use ironlark_mod_fetch::*;
# fn tool(cache_root: &Path, content: &Path, calls: Calls<'_>, printer: &dyn FetchEvents, wanted: &[Wanted]) -> Result<(), FetchError> {
const FILES_AT_ONCE: NonZeroUsize = match NonZeroUsize::new(8) {
    Some(count) => count,
    None => NonZeroUsize::MIN,
};
let options = FetchOptions { files_at_once: FILES_AT_ONCE, progress_every: Duration::from_secs(1) };
let cache = Cache::open(cache_root)?;
let folder = ContentFolder::open(content, &cache, printer)?;
let fetcher = cache.fetcher(calls, options);
let plan = fetcher.plan_into(&folder, wanted)?;
plan.fetch_to_cache(&Stop::new())?;
let outcome = plan.place_into(&folder, LayFile::Copy, &Stop::new())?;
# let _ = outcome;
# Ok(())
# }
```

The launcher, joining a session, stops after the plan to show the size, then fetches with a stop its window can
request:

```no_run
# use ironlark_mod_fetch::*;
# fn launcher(fetcher: &Fetcher<'_>, session_items: &[Wanted], stop: &Stop, show: impl Fn(FilesToFetch)) -> Result<(), FetchError> {
let plan = fetcher.plan(session_items)?;
show(plan.files_to_fetch());
plan.fetch_to_cache(stop)?;
# Ok(())
# }
```

The launcher fetches a build's files by hash, lays a start's folder out from the cache, evicts when
a start ends, and proves the build's files again when one looks damaged:

```no_run
# use std::path::Path;
# use ironlark_mod_fetch::*;
# fn launcher(cache: Cache, calls: FileCalls<'_>, build: &[FileToFetch], options: FetchOptions, start: &Path, mods: &[VersionToLayOut], keep: &KeepSet, limit_bytes: u64, stop: &Stop) -> Result<(), FetchError> {
cache.fetch_files(calls, build, options, stop)?;
cache.lay_out(start, mods, LayFile::Link, stop)?;
let Evicted { eviction, cache } = cache.evict(limit_bytes, keep)?;
let proofs = cache.prove(&keep.files, stop)?;
# let _ = (eviction, proofs);
# Ok(())
# }
```
