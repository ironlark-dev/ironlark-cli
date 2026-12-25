use std::collections::BTreeSet;
use std::sync::atomic::{AtomicUsize, Ordering};

use ironlark_mod_files::{ContentHash, FileList, ListedFile, ModPath};
use serde_json::Value;

use crate::mod_folder::{self, ModFolder, SENT, UPLOAD, hash_of, opened, upload};
use crate::stand_in::{Reply, Request, StandIn};
use crate::{TOKEN, Tool, assert_exit, coded, stderr, stdout};

const PUBLISH: [&str; 2] = ["mod", "publish"];
const ACCEPTED: &str = "accepted username:echo@0.1.0\n";
const REFUSED: &str = "refused username:echo@0.1.0\n";
const UNFINISHED: &str = "unfinished username:echo@0.1.0\n";
const RETRY: &str = "retry username:echo@0.1.0\n";

fn store() -> StandIn {
    StandIn::answering(|_| Reply::json(200, ""))
}

/// The platform of `mod_folder::platform`, with the routes `special` answers taken from it.
fn platform(
    store: &StandIn,
    special: impl Fn(&Request, &str) -> Option<Reply> + Send + 'static,
) -> StandIn {
    let store = store.address().to_string();
    StandIn::answering(move |request| {
        special(request, &store).unwrap_or_else(|| mod_folder::platform(request, &store))
    })
}

fn route(request: &Request, method: &str, path: &str) -> bool {
    request.method == method && request.path == path
}

fn sends(store: &StandIn) -> Vec<Request> {
    store
        .heard()
        .into_iter()
        .filter(|request| request.method == "PUT")
        .collect()
}

fn listed() -> FileList {
    let files = SENT
        .iter()
        .map(|file| match ModPath::parse(file.path) {
            Ok(path) => ListedFile {
                path,
                size: file.text.len() as u64,
                hash: ContentHash::of(file.text.as_bytes()),
            },
            Err(refusal) => panic!("{refusal}"),
        })
        .collect();
    match FileList::new(files) {
        Ok(list) => list,
        Err(refusal) => panic!("{refusal}"),
    }
}

fn distinct_bytes() -> usize {
    let mut seen = BTreeSet::new();
    SENT.iter()
        .filter(|file| seen.insert(file.text))
        .map(|file| file.text.len())
        .sum()
}

#[test]
fn a_mod_under_a_parent_that_names_no_author_is_sent_sealed_and_accepted() {
    let store = store();
    let platform = platform(&store, |_, _| None);
    let folder = ModFolder::echo();
    let output = Tool::signed_in(platform.address()).run_in(folder.dir(), &PUBLISH);

    assert_exit(&output, 0);
    assert_eq!(stdout(&output), ACCEPTED);
    let total: usize = SENT.iter().map(|file| file.text.len()).sum();
    assert_eq!(
        stderr(&output),
        format!(
            "6 files, {total} B; sending 5 files, {} B (0 already stored)\nnot sent: .gitignore, Cargo.toml, README.md, protocol.proto, server/ (1 file),\n  target/ (2 files)\nchecking\n",
            distinct_bytes()
        )
    );

    let heard = platform.heard();
    let routes: Vec<String> = heard
        .iter()
        .map(|request| format!("{} {}", request.method, request.path))
        .collect();
    assert_eq!(
        routes,
        [
            "GET /v1/account".to_string(),
            "GET /v1/mod-file-kinds".to_string(),
            "POST /v1/mod-uploads".to_string(),
            format!("POST /v1/mod-uploads/{UPLOAD}/seal"),
            format!("GET /v1/mod-uploads/{UPLOAD}"),
        ]
    );
    let Some(open) = heard.get(2) else {
        panic!("no open was heard");
    };
    let asked: Value = match serde_json::from_str(&open.body) {
        Ok(asked) => asked,
        Err(error) => panic!("{error}: {}", open.body),
    };
    let list = listed();
    assert_eq!(asked["mod_id"], "username:echo");
    assert_eq!(asked["version"], "0.1.0");
    assert_eq!(asked["content_kinds"], serde_json::json!([]));
    assert!(asked.get("without_content_kinds").is_none());
    assert_eq!(asked["list_layout"], 1);
    assert_eq!(
        asked["list_hash"],
        ContentHash::of(&list.to_bytes()).to_string()
    );
    let paths: Vec<&str> = asked["files"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|file| file["path"].as_str())
        .collect();
    let expected: Vec<&str> = list.files().iter().map(|file| file.path.as_str()).collect();
    assert_eq!(paths, expected);

    let sent = sends(&store);
    assert_eq!(sent.len(), 5);
    for request in &sent {
        assert_eq!(
            request.content_type.as_deref(),
            Some("application/octet-stream")
        );
        assert!(
            SENT.iter()
                .any(|file| request.path.contains(&hash_of(file.text)) && request.body == file.text),
            "{request:?}"
        );
    }
}

#[test]
fn a_reopened_upload_sends_only_what_did_not_arrive() {
    let store = store();
    let arrived = vec![hash_of(mod_folder::MANIFEST), hash_of("door\n")];
    let platform = platform(&store, move |request, store| {
        route(request, "POST", "/v1/mod-uploads").then(|| opened(request, store, &arrived))
    });
    let folder = ModFolder::echo();
    let output = Tool::signed_in(platform.address()).run_in(folder.dir(), &PUBLISH);

    assert_exit(&output, 0);
    assert!(
        stderr(&output).contains(&format!(
            "; sending 3 files, {} B (2 already stored)\n",
            "server component\nclient component\nprotocol\n".len()
        )),
        "{}",
        stderr(&output)
    );
    assert_eq!(sends(&store).len(), 3);
}

#[test]
fn an_upload_already_being_checked_is_only_waited_for() {
    let store = store();
    let platform = platform(&store, |request, _| {
        route(request, "POST", "/v1/mod-uploads").then(|| Reply::json(200, &upload("checking")))
    });
    let folder = ModFolder::echo();
    let output = Tool::signed_in(platform.address()).run_in(folder.dir(), &PUBLISH);

    assert_exit(&output, 0);
    assert_eq!(stdout(&output), ACCEPTED);
    assert_eq!(stderr(&output), "checking\n");
    assert!(sends(&store).is_empty());
    assert!(
        !platform
            .heard()
            .iter()
            .any(|request| request.path.ends_with("/seal"))
    );
}

#[test]
fn a_refused_upload_tells_each_reason_and_one_verdict_line() {
    let store = store();
    let platform = platform(&store, |request, _| {
        route(request, "GET", &format!("/v1/mod-uploads/{UPLOAD}")).then(|| {
            Reply::json(
                200,
                &format!(
                    r#"{{"upload_id":"{UPLOAD}","state":"refused","reasons":[
                        {{"file":"echo_server.wasm","code":"not_a_component","text":"a core module, not a component; build it with the SDK"}},
                        {{"file":null,"code":"check_timed_out","text":"was not checked in time; publish again"}}]}}"#
                ),
            )
        })
    });
    let folder = ModFolder::echo();
    let output = Tool::signed_in(platform.address()).run_in(folder.dir(), &PUBLISH);

    assert_exit(&output, 1);
    assert_eq!(stdout(&output), REFUSED);
    assert!(
        stderr(&output).ends_with(
            "checking\nerror: the platform's checks refused it\n  echo_server.wasm: a core module, not a component; build it with the SDK\n  was not checked in time; publish again\n"
        ),
        "{}",
        stderr(&output)
    );
}

#[test]
fn an_upload_in_flight_with_other_files_is_refused_at_open() {
    let store = store();
    let message = "an upload of username:echo@0.1.0 with other files is being checked";
    let platform = platform(&store, move |request, _| {
        route(request, "POST", "/v1/mod-uploads")
            .then(|| Reply::json(409, &coded("upload_in_flight", message)))
    });
    let folder = ModFolder::echo();
    let output = Tool::signed_in(platform.address()).run_in(folder.dir(), &PUBLISH);

    assert_exit(&output, 1);
    assert_eq!(stdout(&output), REFUSED);
    assert_eq!(
        stderr(&output),
        format!(
            "error: an upload of this version is in flight; wait for it, or end it with `ironlark-cli upload cancel <mod_id>@<version>`\n  {message}\n"
        )
    );
}

#[test]
fn each_content_kind_flag_is_sent_in_its_list_and_a_kind_this_tool_does_not_know_is_sent_as_its_word()
 {
    let store = store();
    let platform = platform(&store, |_, _| None);
    let folder = ModFolder::echo();
    let output = Tool::signed_in(platform.address()).run_in(
        folder.dir(),
        &[
            "mod",
            "publish",
            "--content-kind",
            "adult",
            "--content-kind",
            "violence",
            "--without-content-kind",
            "gore",
        ],
    );

    assert_exit(&output, 0);
    let heard = platform.heard();
    let Some(open) = heard
        .iter()
        .find(|request| route(request, "POST", "/v1/mod-uploads"))
    else {
        panic!("no open was heard");
    };
    let asked: Value = match serde_json::from_str(&open.body) {
        Ok(asked) => asked,
        Err(error) => panic!("{error}: {}", open.body),
    };
    assert_eq!(
        asked["content_kinds"],
        serde_json::json!(["adult", "violence"])
    );
    assert_eq!(asked["without_content_kinds"], serde_json::json!(["gore"]));
}

#[test]
fn a_content_kind_left_out_is_refused_at_open_and_says_both_ways_to_answer() {
    let store = store();
    let message = "the newest version of this mod, or an unfinished upload of it, declared: adult";
    let platform = platform(&store, move |request, _| {
        route(request, "POST", "/v1/mod-uploads")
            .then(|| Reply::json(409, &coded("content_kind_left_out", message)))
    });
    let folder = ModFolder::echo();
    let output = Tool::signed_in(platform.address()).run_in(folder.dir(), &PUBLISH);

    assert_exit(&output, 1);
    assert_eq!(stdout(&output), REFUSED);
    assert_eq!(
        stderr(&output),
        format!(
            "error: the newest version of this mod, or an unfinished upload of it, has a content kind, named below, that this version leaves out; give it again with `--content-kind <kind>`, or publish with `--without-content-kind <kind>` when this version does not have it\n  {message}\n"
        )
    );
}

#[test]
fn an_unknown_content_kind_is_refused_at_open_with_the_kinds_the_platform_names() {
    let store = store();
    let message = "the content kinds are adult";
    let platform = platform(&store, move |request, _| {
        route(request, "POST", "/v1/mod-uploads")
            .then(|| Reply::json(422, &coded("content_kind_unknown", message)))
    });
    let folder = ModFolder::echo();
    let output = Tool::signed_in(platform.address()).run_in(
        folder.dir(),
        &["mod", "publish", "--content-kind", "banana"],
    );

    assert_exit(&output, 1);
    assert_eq!(stdout(&output), REFUSED);
    assert_eq!(
        stderr(&output),
        format!(
            "error: the platform does not know that content kind; use one of the kinds it names below\n  {message}\n"
        )
    );
}

#[test]
fn files_that_did_not_arrive_are_sent_once_more_before_a_second_seal() {
    let store = store();
    let seals = AtomicUsize::new(0);
    let opens = AtomicUsize::new(0);
    let missing = hash_of("client component\n");
    let platform = platform(&store, move |request, store| {
        if route(request, "POST", "/v1/mod-uploads") && opens.fetch_add(1, Ordering::SeqCst) > 0 {
            let arrived: Vec<String> = SENT
                .iter()
                .map(|file| hash_of(file.text))
                .filter(|hash| *hash != missing)
                .collect();
            return Some(opened(request, store, &arrived));
        }
        if route(request, "POST", &format!("/v1/mod-uploads/{UPLOAD}/seal"))
            && seals.fetch_add(1, Ordering::SeqCst) == 0
        {
            return Some(Reply::json(
                409,
                r#"{"error":"Conflict","code":"files_missing","message":"not every file arrived","reasons":[{"file":"echo_client.wasm","code":"not_received","text":"was not received"}]}"#,
            ));
        }
        None
    });
    let folder = ModFolder::echo();
    let output = Tool::signed_in(platform.address()).run_in(folder.dir(), &PUBLISH);

    assert_exit(&output, 0);
    assert_eq!(stdout(&output), ACCEPTED);
    let sent = sends(&store);
    assert_eq!(sent.len(), 6);
    assert_eq!(
        sent.iter()
            .filter(|request| request.body == "client component\n")
            .count(),
        2
    );
}

#[test]
fn a_second_files_missing_is_the_verdict() {
    let store = store();
    let platform = platform(&store, |request, _| {
        route(request, "POST", &format!("/v1/mod-uploads/{UPLOAD}/seal")).then(|| {
            Reply::json(
                409,
                r#"{"error":"Conflict","code":"files_missing","message":"not every file arrived","reasons":[{"file":"echo_client.wasm","code":"not_received","text":"was not received"}]}"#,
            )
        })
    });
    let folder = ModFolder::echo();
    let output = Tool::signed_in(platform.address()).run_in(folder.dir(), &PUBLISH);

    assert_exit(&output, 1);
    assert_eq!(stdout(&output), REFUSED);
    assert!(
        stderr(&output)
            .ends_with("error: not every file reached the store; run `ironlark-cli mod publish` again\n  not every file arrived\n  echo_client.wasm: was not received\n"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn a_limit_on_requests_asks_for_a_retry() {
    let store = store();
    let platform = platform(&store, |request, _| {
        route(request, "POST", "/v1/mod-uploads").then(|| {
            Reply::json(
                429,
                &coded(
                    "requests_at_limit",
                    "this account made 1200 requests this hour",
                ),
            )
        })
    });
    let folder = ModFolder::echo();
    let output = Tool::signed_in(platform.address()).run_in(folder.dir(), &PUBLISH);

    assert_exit(&output, 3);
    assert_eq!(stdout(&output), RETRY);
    assert!(
        stderr(&output).contains("a retry may succeed"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn a_platform_that_cannot_be_reached_asks_for_a_retry() {
    let gone = StandIn::hanging_up();
    let folder = ModFolder::echo();
    let output = Tool::signed_in(gone.address()).run_in(folder.dir(), &PUBLISH);
    assert_exit(&output, 3);
    assert_eq!(stdout(&output), "");
}

#[test]
fn a_token_refused_while_waiting_says_the_upload_may_still_complete() {
    let store = store();
    let platform = platform(&store, |request, _| {
        route(request, "GET", &format!("/v1/mod-uploads/{UPLOAD}")).then(|| {
            Reply::json(
                401,
                &coded("token_ended", "token `ci` of author `username` has ended"),
            )
        })
    });
    let folder = ModFolder::echo();
    let output = Tool::new(platform.address()).run_in_with_token(folder.dir(), &PUBLISH, TOKEN);

    assert_exit(&output, 1);
    assert_eq!(stdout(&output), REFUSED);
    assert!(
        stderr(&output).ends_with("error: the token ended; the upload may still complete\n"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn a_session_refused_while_waiting_says_to_sign_in_and_publish_again() {
    let store = store();
    let platform = platform(&store, |request, _| {
        route(request, "GET", &format!("/v1/mod-uploads/{UPLOAD}")).then(|| {
            Reply::json(
                401,
                &coded(
                    "session_refused",
                    "the session is unknown, ended or expired",
                ),
            )
        })
    });
    let folder = ModFolder::echo();
    let output = Tool::signed_in(platform.address()).run_in(folder.dir(), &PUBLISH);

    assert_exit(&output, 1);
    assert_eq!(stdout(&output), REFUSED);
    assert!(
        stderr(&output).ends_with(
            "error: the session ended, and the upload goes on without it; sign in again with `ironlark-cli account signin`, then run `ironlark-cli mod publish` again for its verdict\n"
        ),
        "{}",
        stderr(&output)
    );
}

#[test]
fn a_file_changed_while_it_is_sent_is_refused() {
    let store = store();
    let folder = ModFolder::echo();
    let changed = folder.dir().join("echo_client.wasm");
    let platform = platform(&store, move |request, store| {
        route(request, "POST", "/v1/mod-uploads").then(|| {
            if let Err(error) = std::fs::write(&changed, "client component, rebuilt\n") {
                panic!("{error}");
            }
            opened(request, store, &[])
        })
    });
    let output = Tool::signed_in(platform.address()).run_in(folder.dir(), &PUBLISH);

    assert_exit(&output, 1);
    assert!(
        stderr(&output).contains("error: echo_client.wasm changed while it was being sent"),
        "{}",
        stderr(&output)
    );
    assert!(
        !sends(&store)
            .iter()
            .any(|request| request.body.starts_with("client"))
    );
}

#[test]
fn kinds_this_tool_cannot_read_refuse_before_any_file_is_read() {
    let store = store();
    let platform = platform(&store, |request, _| {
        route(request, "GET", "/v1/mod-file-kinds").then(|| {
            Reply::json(
                200,
                r#"{"kinds":[{"role":"model","place":"nearby","extension":"glb"}]}"#,
            )
        })
    });
    let folder = ModFolder::echo();
    let output = Tool::signed_in(platform.address()).run_in(folder.dir(), &PUBLISH);

    assert_exit(&output, 1);
    assert_eq!(
        stderr(&output),
        "error: the platform accepts file kinds this tool cannot read; update ironlark-cli\n"
    );
    assert!(
        !platform
            .heard()
            .iter()
            .any(|request| request.method == "POST")
    );
}

#[test]
fn a_file_of_an_accepted_kind_on_a_path_windows_refuses_is_refused() {
    let store = store();
    let platform = platform(&store, |_, _| None);
    let folder = ModFolder::echo();
    folder.write("models/aux.glb", "door\n");
    let output = Tool::signed_in(platform.address()).run_in(folder.dir(), &PUBLISH);

    assert_exit(&output, 1);
    assert_eq!(
        stderr(&output),
        "error: models/aux.glb: \"aux\" is a name Windows reserves\n"
    );
}

#[test]
fn a_file_of_no_kind_on_a_path_windows_refuses_is_only_left_out() {
    let store = store();
    let platform = platform(&store, |_, _| None);
    let folder = ModFolder::echo();
    folder.write("notes/aux.txt", "notes\n");
    let output = Tool::signed_in(platform.address()).run_in(folder.dir(), &PUBLISH);

    assert_exit(&output, 0);
    assert!(
        stderr(&output).contains(" notes/ (1 file),"),
        "{}",
        stderr(&output)
    );
}

#[cfg(unix)]
#[test]
fn a_link_is_left_out_and_named_so() {
    let store = store();
    let platform = platform(&store, |_, _| None);
    let folder = ModFolder::echo();
    if let Err(error) = std::os::unix::fs::symlink(
        folder.dir().join("models/door.glb"),
        folder.dir().join("linked.glb"),
    ) {
        panic!("{error}");
    }
    let output = Tool::signed_in(platform.address()).run_in(folder.dir(), &PUBLISH);

    assert_exit(&output, 0);
    assert!(
        stderr(&output).contains(" linked.glb (link),"),
        "{}",
        stderr(&output)
    );
    assert_eq!(sends(&store).len(), 5);
}

#[test]
fn a_manifest_without_a_version_is_refused_before_any_upload() {
    let store = store();
    let platform = platform(&store, |_, _| None);
    let folder = ModFolder::echo();
    folder.write("mod.toml", "[mod]\n");
    let output = Tool::signed_in(platform.address()).run_in(folder.dir(), &PUBLISH);

    assert_exit(&output, 1);
    assert!(
        stderr(&output).contains("no `[mod] version`"),
        "{}",
        stderr(&output)
    );
    assert!(
        !platform
            .heard()
            .iter()
            .any(|request| request.path.starts_with("/v1/mod-"))
    );
}

#[test]
fn the_kinds_the_platform_names_are_the_ones_a_publish_follows() {
    let store = store();
    let platform = platform(&store, |request, _| {
        route(request, "GET", "/v1/mod-file-kinds").then(|| {
            Reply::json(
                200,
                r#"{"kinds":[{"role":"mod_toml","place":"root","name":"mod.toml"},{"role":"notes","place":"anywhere","extension":"MD"}]}"#,
            )
        })
    });
    let folder = ModFolder::echo();
    let output = Tool::signed_in(platform.address()).run_in(folder.dir(), &PUBLISH);

    assert_exit(&output, 0);
    let mut bodies: Vec<String> = sends(&store)
        .into_iter()
        .map(|request| request.body)
        .collect();
    bodies.sort();
    assert_eq!(bodies, ["[mod]\nversion = \"0.1.0\"\n", "echo\n"]);
}

#[test]
fn a_file_larger_than_its_kind_takes_is_refused_before_the_upload_opens() {
    let store = store();
    let platform = platform(&store, |request, _| {
        route(request, "GET", "/v1/mod-file-kinds").then(|| {
            Reply::json(
                200,
                r#"{"kinds":[{"role":"mod_toml","place":"root","name":"mod.toml"},{"role":"model","place":"anywhere","extension":"glb","file_bytes":4}]}"#,
            )
        })
    });
    let folder = ModFolder::echo();
    let output = Tool::signed_in(platform.address()).run_in(folder.dir(), &PUBLISH);

    assert_exit(&output, 1);
    assert_eq!(stdout(&output), REFUSED);
    assert!(
        stderr(&output).contains(" is 5 B, more than the 4 B its kind takes"),
        "{}",
        stderr(&output)
    );
    assert!(
        !platform
            .heard()
            .iter()
            .any(|request| request.method == "POST")
    );
}

#[test]
fn no_send_address_reaches_standard_error_at_any_verbosity() {
    let store = store();
    let platform = platform(&store, |_, _| None);
    let folder = ModFolder::echo();
    let mut loud = vec!["-vvv"];
    loud.extend(PUBLISH);
    let output = Tool::signed_in(platform.address()).run_in(folder.dir(), &loud);

    assert_exit(&output, 0);
    assert_eq!(sends(&store).len(), 5);
    assert!(
        !stderr(&output).contains("X-Amz-Signature"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn a_state_this_tool_does_not_know_is_shown_and_waited_through() {
    let store = store();
    let reads = AtomicUsize::new(0);
    let platform = platform(&store, move |request, _| {
        route(request, "GET", &format!("/v1/mod-uploads/{UPLOAD}")).then(|| {
            if reads.fetch_add(1, Ordering::SeqCst) == 0 {
                Reply::json(200, &upload("held_for_review"))
            } else {
                Reply::json(200, &upload("accepted"))
            }
        })
    });
    let folder = ModFolder::echo();
    let output = Tool::signed_in(platform.address()).run_in(folder.dir(), &PUBLISH);

    assert_exit(&output, 0);
    assert_eq!(stdout(&output), ACCEPTED);
    assert!(
        stderr(&output).ends_with("checking\nheld_for_review\n"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn a_poll_that_fails_once_is_tried_again() {
    let store = store();
    let reads = AtomicUsize::new(0);
    let platform = platform(&store, move |request, _| {
        route(request, "GET", &format!("/v1/mod-uploads/{UPLOAD}")).then(|| {
            if reads.fetch_add(1, Ordering::SeqCst) == 0 {
                Reply::json(503, &coded("internal", "internal error"))
            } else {
                Reply::json(200, &upload("accepted"))
            }
        })
    });
    let folder = ModFolder::echo();
    let output = Tool::signed_in(platform.address()).run_in(folder.dir(), &PUBLISH);
    assert_exit(&output, 0);
    assert_eq!(stdout(&output), ACCEPTED);
}

#[test]
fn a_store_that_refuses_an_address_once_gets_a_fresh_one() {
    let refused = AtomicUsize::new(0);
    let store = StandIn::answering(move |_| {
        if refused.fetch_add(1, Ordering::SeqCst) == 0 {
            Reply::json(403, "")
        } else {
            Reply::json(200, "")
        }
    });
    let platform = platform(&store, |_, _| None);
    let folder = ModFolder::echo();
    let output = Tool::signed_in(platform.address()).run_in(folder.dir(), &PUBLISH);
    assert_exit(&output, 0);
    let opened = platform
        .heard()
        .iter()
        .filter(|request| route(request, "POST", "/v1/mod-uploads"))
        .count();
    assert_eq!(opened, 2);
}

#[test]
fn a_failure_that_says_nothing_of_what_happened_is_unfinished_and_says_how_to_find_out() {
    let store = store();
    let platform = platform(&store, |request, _| {
        route(request, "POST", "/v1/mod-uploads").then(|| Reply::json(500, "{}"))
    });
    let folder = ModFolder::echo();
    let output = Tool::signed_in(platform.address()).run_in(folder.dir(), &PUBLISH);
    assert_exit(&output, 3);
    assert_eq!(stdout(&output), UNFINISHED);
    assert!(
        stderr(&output).contains("it may or may not have happened; run the same command again: it takes up the upload where it stands"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn a_store_that_refuses_every_address_asks_for_a_retry() {
    let store = StandIn::answering(|_| Reply::json(403, ""));
    let platform = platform(&store, |_, _| None);
    let folder = ModFolder::echo();
    let output = Tool::signed_in(platform.address()).run_in(folder.dir(), &PUBLISH);
    assert_exit(&output, 3);
    assert_eq!(stdout(&output), RETRY);
    assert!(
        stderr(&output).contains("with status 403"),
        "{}",
        stderr(&output)
    );
}

#[cfg(unix)]
#[test]
fn a_linked_manifest_is_refused_before_any_call() {
    let store = store();
    let platform = platform(&store, |_, _| None);
    let folder = ModFolder::echo();
    let manifest = folder.dir().join("mod.toml");
    let elsewhere = folder.dir().with_file_name("elsewhere.toml");
    assert!(std::fs::rename(&manifest, &elsewhere).is_ok());
    assert!(std::os::unix::fs::symlink(&elsewhere, &manifest).is_ok());
    let output = Tool::signed_in(platform.address()).run_in(folder.dir(), &PUBLISH);
    assert_exit(&output, 1);
    assert!(
        stderr(&output).contains("`mod.toml` is a link"),
        "{}",
        stderr(&output)
    );
}

#[cfg(unix)]
#[test]
fn an_unreadable_file_is_refused_by_name_and_an_unreadable_folder_is_left_out() {
    use std::os::unix::fs::PermissionsExt;

    if runs_as_root() {
        return;
    }
    let store = store();
    let platform = platform(&store, |_, _| None);
    let folder = ModFolder::echo();
    let locked = folder.dir().join("target");
    assert!(std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).is_ok());
    let output = Tool::signed_in(platform.address()).run_in(folder.dir(), &PUBLISH);
    let _ = std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755));
    assert_exit(&output, 0);
    assert!(
        stderr(&output).contains("target/ (not readable)"),
        "{}",
        stderr(&output)
    );

    let unreadable = folder.dir().join("protocol.pb");
    assert!(std::fs::set_permissions(&unreadable, std::fs::Permissions::from_mode(0o000)).is_ok());
    let output = Tool::signed_in(platform.address()).run_in(folder.dir(), &PUBLISH);
    let _ = std::fs::set_permissions(&unreadable, std::fs::Permissions::from_mode(0o644));
    assert_exit(&output, 1);
    assert_eq!(stdout(&output), REFUSED);
    assert!(
        stderr(&output).contains("protocol.pb cannot be read"),
        "{}",
        stderr(&output)
    );
}

#[cfg(unix)]
fn runs_as_root() -> bool {
    std::fs::metadata("/proc/self").is_ok_and(|metadata| {
        use std::os::unix::fs::MetadataExt;
        metadata.uid() == 0
    })
}
