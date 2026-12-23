use std::fs;
use std::sync::{Arc, Mutex};

use crate::fetching::{Catalogue, Offered, text};
use crate::stand_in::{Reply, Request, StandIn};
use crate::{Tool, assert_exit, coded, stderr, stdout};

fn echo(version: &'static str, server: &str) -> Offered {
    let manifest = format!("[mod]\nversion = \"{version}\"\n");
    Offered::new(
        "mirren:echo",
        version,
        &[
            text("mod.toml", &manifest),
            text("echo_server.wasm", server),
            text("models/door.glb", "door"),
            text("models/copy.glb", "door"),
        ],
    )
    .needing("ironlark:std", "^0.1")
}

fn badgrass() -> Offered {
    Offered::new(
        "ironlark:badgrass",
        "1.0.0",
        &[
            text("mod.toml", "[mod]\nversion = \"1.0.0\"\n"),
            text("map.toml", "[map]\n"),
        ],
    )
}

/// What the store does on each read, so a test can make it lie.
type Store = Arc<dyn Fn(&Request, &Catalogue) -> Option<Reply> + Send + Sync>;

/// A store and a platform over the same offered versions; `store_lies` may answer a read in its place.
struct World {
    store: StandIn,
    platform: StandIn,
}

impl World {
    fn new(
        offered: Vec<Offered>,
        store_lies: Store,
        platform_says: impl Fn(&Request) -> Option<Reply> + Send + 'static,
    ) -> Self {
        let shared = Arc::new(Mutex::new(offered));
        let for_store = Arc::clone(&shared);
        let store = StandIn::answering(move |request| {
            let catalogue = Catalogue {
                offered: for_store
                    .lock()
                    .map_or_else(|_| Vec::new(), |offered| offered.clone()),
                store: String::new(),
                hashes_per_address_request: 256,
            };
            store_lies(request, &catalogue).unwrap_or_else(|| catalogue.read(request))
        });
        let address = store.address().to_string();
        let platform = StandIn::answering(move |request| {
            if let Some(said) = platform_says(request) {
                return said;
            }
            let catalogue = Catalogue {
                offered: shared
                    .lock()
                    .map_or_else(|_| Vec::new(), |offered| offered.clone()),
                store: address.clone(),
                hashes_per_address_request: 256,
            };
            catalogue
                .answer(request)
                .unwrap_or_else(|| Reply::json(404, &coded("not_found", "no such route")))
        });
        Self { store, platform }
    }

    fn honest(offered: Vec<Offered>) -> Self {
        Self::new(offered, Arc::new(|_, _| None), |_| None)
    }
}

fn fetched(tool: &Tool, ids: &[&str]) -> std::process::Output {
    let content = tool.content();
    let content = content.to_string_lossy().into_owned();
    let mut args = vec!["mod", "fetch"];
    args.extend(ids);
    args.extend(["--content", content.as_str()]);
    tool.run(&args)
}

#[test]
fn the_first_fetch_takes_a_version_places_both_and_names_the_need_not_in_the_folder() {
    let world = World::honest(vec![echo("0.1.4", "server"), badgrass()]);
    let tool = Tool::signed_in(world.platform.address());
    let output = fetched(&tool, &["mirren:echo", "ironlark:badgrass@1.0.0"]);

    assert_exit(&output, 0);
    assert_eq!(stdout(&output), "2 mods in place (2 placed now)\n");
    assert_eq!(
        stderr(&output),
        format!(
            "mirren:echo: taking 0.1.4\nfetching 5 files, 64 B (0 already here)\nmirren:echo needs ironlark:std ^0.1, which is not in this folder; fetch it too: ironlark-cli mod fetch ironlark:std --content {}\n",
            tool.content().display()
        )
    );
    let again = fetched(&tool, &["mirren:echo", "ironlark:badgrass@1.0.0"]);
    assert_exit(&again, 0);
    assert!(!stderr(&again).contains("fetching"), "{}", stderr(&again));
    let placed = tool.content().join("workshop").join("mirren").join("echo");
    assert_eq!(
        fs::read_to_string(placed.join("echo_server.wasm")).map_err(|error| error.to_string()),
        Ok("server".to_string())
    );
    let record = match fs::read_to_string(tool.content().join("placed-mods.toml")) {
        Ok(record) => record,
        Err(error) => panic!("{error}"),
    };
    assert!(
        record.contains("id = \"mirren:echo\"") && record.contains("version = \"0.1.4\""),
        "{record}"
    );
}

#[test]
fn a_new_version_with_one_file_changed_fetches_one_file() {
    let world = World::honest(vec![echo("0.1.4", "server"), echo("0.1.6", "server!")]);
    let tool = Tool::signed_in(world.platform.address());
    assert_exit(&fetched(&tool, &["mirren:echo@0.1.4"]), 0);
    let output = fetched(&tool, &["mirren:echo@0.1.6"]);

    assert_exit(&output, 0);
    assert_eq!(stdout(&output), "1 mod in place (1 placed now)\n");
    assert!(
        stderr(&output).starts_with("fetching 2 files, 31 B (1 already here)\n"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn an_id_or_a_version_the_platform_cannot_give_places_nothing() {
    let world = World::honest(vec![echo("0.1.4", "server")]);
    let tool = Tool::signed_in(world.platform.address());
    let output = fetched(&tool, &["mirren:nothing", "mirren:echo@9.9.9"]);

    assert_exit(&output, 1);
    assert_eq!(stdout(&output), "nothing placed\n");
    assert_eq!(
        stderr(&output),
        "mirren:nothing: unavailable (no such mod or version, or taken down)\nmirren:echo@9.9.9: unavailable (no such mod or version, or taken down)\nerror: nothing was placed; correct or remove those ids and run again\n"
    );
    assert!(!world.store.heard().iter().any(|request| {
        !request
            .path
            .contains(&echo("0.1.4", "server").list_hash().to_string())
            && request.method == "GET"
    }));
}

#[test]
fn an_unknown_item_code_is_unavailable() {
    let world = World::new(
        vec![echo("0.1.4", "server")],
        Arc::new(|_, _| None),
        |request| {
            (request.path == "/v1/mod-fetch-plans").then(|| {
                Reply::json(200, r#"{"hashes_per_address_request":256,"items":[{"wanted":{"mod_id":"mirren:echo","version":null},"code":"held_for_review"}]}"#)
            })
        },
    );
    let tool = Tool::signed_in(world.platform.address());
    let output = fetched(&tool, &["mirren:echo"]);
    assert_exit(&output, 1);
    assert_eq!(stdout(&output), "nothing placed\n");
}

#[test]
fn a_folder_no_fetch_placed_is_left_as_it_is() {
    let world = World::honest(vec![echo("0.1.4", "server")]);
    let tool = Tool::signed_in(world.platform.address());
    let own = tool.content().join("workshop").join("mirren").join("echo");
    assert!(
        fs::create_dir_all(&own)
            .and_then(|()| fs::write(own.join("mine.txt"), "mine"))
            .is_ok()
    );
    let output = fetched(&tool, &["mirren:echo"]);

    assert_exit(&output, 1);
    assert!(stderr(&output).contains("was not placed by a fetch, so it is left as it is; move it away to let the fetch place this mod"), "{}", stderr(&output));
    assert_eq!(
        fs::read_dir(&own)
            .map(Iterator::count)
            .map_err(|error| error.to_string()),
        Ok(1)
    );
    assert!(
        world.store.heard().is_empty(),
        "a file was read before the refusal"
    );
    assert!(
        world.platform.heard().is_empty(),
        "the platform was asked before the refusal"
    );
}

#[test]
fn a_record_of_another_layout_is_refused() {
    let world = World::honest(vec![echo("0.1.4", "server")]);
    let tool = Tool::signed_in(world.platform.address());
    assert!(
        fs::create_dir_all(tool.content())
            .and_then(|()| fs::write(tool.content().join("placed-mods.toml"), "layout = 2\n"))
            .is_ok()
    );
    let output = fetched(&tool, &["mirren:echo"]);
    assert_exit(&output, 1);
    assert_eq!(
        stderr(&output),
        "error: this folder's record is of a layout this tool cannot read; update ironlark-cli\n"
    );
}

#[test]
fn a_limit_on_requests_asks_for_a_retry() {
    let world = World::new(
        vec![echo("0.1.4", "server")],
        Arc::new(|_, _| None),
        |request| {
            (request.path == "/v1/mod-fetch-plans").then(|| {
                Reply::json(
                    429,
                    &coded(
                        "requests_at_limit",
                        "this account made 1200 requests this hour",
                    ),
                )
            })
        },
    );
    let tool = Tool::signed_in(world.platform.address());
    let output = fetched(&tool, &["mirren:echo"]);
    assert_exit(&output, 3);
    assert!(
        stderr(&output).contains("error: this account has made as many requests this hour as the platform takes; run the command again later\n  this account made 1200 requests this hour"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn a_store_that_ignores_a_range_is_refused() {
    let world = World::new(
        vec![echo("0.1.4", "a server long enough to cut")],
        Arc::new(|request, catalogue| {
            request.range.is_some().then(|| {
                let whole = Request {
                    range: None,
                    ..request.clone()
                };
                catalogue.read(&whole)
            })
        }),
        |_| None,
    );
    let tool = Tool::signed_in(world.platform.address());
    let hash = ironlark_mod_files::ContentHash::of(b"a server long enough to cut").to_string();
    let part = tool
        .mod_cache()
        .join("blobs")
        .join(&hash[..2])
        .join(format!("{hash}.part"));
    assert!(
        part.parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| fs::write(&part, "a server"))
            .is_ok()
    );
    let output = fetched(&tool, &["mirren:echo"]);
    assert_exit(&output, 3);
    assert!(
        stderr(&output)
            .contains("the platform's file storage ignored a read from byte 8; run again later"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn a_store_that_sends_wrong_bytes_or_a_list_that_is_not_its_name_places_nothing() {
    let server = ironlark_mod_files::ContentHash::of(b"server").to_string();
    let world = World::new(
        vec![echo("0.1.4", "server")],
        Arc::new(move |request, _| {
            request
                .path
                .contains(&server)
                .then(|| Reply::json(200, "sErver"))
        }),
        |_| None,
    );
    let tool = Tool::signed_in(world.platform.address());
    let output = fetched(&tool, &["mirren:echo"]);
    assert_exit(&output, 3);
    assert!(
        stderr(&output).contains("did not match its name twice; nothing wrong was placed"),
        "{}",
        stderr(&output)
    );
    assert!(
        !tool
            .content()
            .join("workshop")
            .join("mirren")
            .join("echo")
            .exists()
    );

    let world = World::new(
        vec![echo("0.1.4", "server")],
        Arc::new(|_, _| Some(Reply::json(200, "ironlark-file-list 1\n"))),
        |_| None,
    );
    let tool = Tool::signed_in(world.platform.address());
    let output = fetched(&tool, &["mirren:echo"]);
    assert_exit(&output, 3);
    assert!(stderr(&output).contains("file list"), "{}", stderr(&output));
}

#[test]
fn ids_are_read_before_any_call() {
    let world = World::honest(vec![echo("0.1.4", "server")]);
    let tool = Tool::signed_in(world.platform.address());
    let output = fetched(&tool, &["echo"]);
    assert_exit(&output, 1);
    assert!(
        stderr(&output).contains("an id names its author: <author>:<name>"),
        "{}",
        stderr(&output)
    );
    let output = fetched(&tool, &["mirren:echo", "mirren:echo@0.1.4"]);
    assert_exit(&output, 1);
    assert!(
        stderr(&output).contains("mirren:echo is asked twice"),
        "{}",
        stderr(&output)
    );
    let output = fetched(&tool, &["mirren:echo@one"]);
    assert_exit(&output, 1);
    assert!(
        stderr(&output).contains("`one` is not a version: write a semantic version such as 0.1.4"),
        "{}",
        stderr(&output)
    );
    assert!(world.platform.heard().is_empty());
}

#[test]
fn the_plan_sets_how_many_hashes_one_address_request_takes() {
    let offered = vec![echo("0.1.4", "server")];
    let shared = Arc::new(Mutex::new(offered));
    let for_store = Arc::clone(&shared);
    let store = StandIn::answering(move |request| {
        let catalogue = Catalogue {
            offered: for_store
                .lock()
                .map_or_else(|_| Vec::new(), |offered| offered.clone()),
            store: String::new(),
            hashes_per_address_request: 1,
        };
        catalogue.read(request)
    });
    let address = store.address().to_string();
    let platform = StandIn::answering(move |request| {
        let catalogue = Catalogue {
            offered: shared
                .lock()
                .map_or_else(|_| Vec::new(), |offered| offered.clone()),
            store: address.clone(),
            hashes_per_address_request: 1,
        };
        catalogue
            .answer(request)
            .unwrap_or_else(|| Reply::json(404, ""))
    });
    let tool = Tool::signed_in(platform.address());
    assert_exit(&fetched(&tool, &["mirren:echo"]), 0);
    let requests: Vec<serde_json::Value> = platform
        .heard()
        .iter()
        .filter(|request| request.path == "/v1/mod-file-addresses")
        .filter_map(|request| serde_json::from_str(&request.body).ok())
        .collect();
    assert_eq!(requests.len(), 3);
    assert!(
        requests
            .iter()
            .all(|request| request["versions"][0]["hashes"].as_array().map(Vec::len) == Some(1))
    );
}

#[test]
fn the_cache_is_shown_and_cleared() {
    let world = World::honest(vec![echo("0.1.4", "server")]);
    let tool = Tool::signed_in(world.platform.address());
    assert_exit(&fetched(&tool, &["mirren:echo"]), 0);
    let shown = tool.run(&["mod", "cache", "show"]);
    assert_exit(&shown, 0);
    let root = tool.mod_cache().display().to_string();
    assert!(
        stdout(&shown).starts_with(&format!("{root}: 4 files, ")),
        "{}",
        stdout(&shown)
    );
    let cleared = tool.run(&["mod", "cache", "clear"]);
    assert_exit(&cleared, 0);
    assert_eq!(stdout(&cleared), format!("cleared {root}\n"));
    assert_eq!(
        stdout(&tool.run(&["mod", "cache", "show"])),
        format!("{root}: 0 files, 0 B\n")
    );
}
