use crate::mod_folder::{ModFolder, UPLOAD, upload};
use crate::stand_in::{Reply, Request, StandIn};
use crate::{Tool, assert_exit, coded, stderr, stdout};

const SESSION_ACCOUNT: &str = r#"{"account":{"name":"Username","email":"username@example.invalid"},"author":{"handle":"username"}}"#;

/// A platform holding one in-flight upload of `username:echo` in `state`, whose cancel answers `cancelled`.
fn platform(state: &'static str, cancelled: Reply) -> StandIn {
    StandIn::answering(move |request: &Request| {
        let path = request.path.as_str();
        match request.method.as_str() {
            "GET" if path == "/v1/account" => Reply::json(200, SESSION_ACCOUNT),
            "GET" if path.starts_with("/v1/mod-uploads?") => {
                Reply::json(200, &format!(r#"{{"uploads":[{}]}}"#, upload(state)))
            }
            "GET" if path == format!("/v1/mod-uploads/{UPLOAD}") => {
                Reply::json(200, &upload(state))
            }
            "POST" if path == format!("/v1/mod-uploads/{UPLOAD}/cancel") => cancelled.clone(),
            _ => Reply::json(404, &coded("not_found", "no such route")),
        }
    })
}

fn state_wrong() -> Reply {
    Reply::json(409, &coded("upload_state_wrong", "the upload is not open"))
}

#[test]
fn an_open_upload_named_on_the_command_line_is_cancelled_from_anywhere() {
    let platform = platform("open", Reply::json(200, &upload("abandoned")));
    let output =
        Tool::signed_in(platform.address()).run(&["upload", "cancel", "username:echo@0.1.2"]);

    assert_exit(&output, 0);
    assert_eq!(stdout(&output), "cancelled username:echo@0.1.2\n");
    let heard = platform.heard();
    assert!(
        heard
            .iter()
            .any(|request| request.path == "/v1/mod-uploads?mod_id=username:echo&version=0.1.2"),
        "{heard:?}"
    );
    assert!(!heard.iter().any(|request| request.path == "/v1/account"));
}

#[test]
fn without_a_name_the_mod_in_this_folder_at_its_version_is_cancelled() {
    let platform = platform("open", Reply::json(200, &upload("abandoned")));
    let folder = ModFolder::echo();
    let output = Tool::signed_in(platform.address()).run_in(folder.dir(), &["upload", "cancel"]);

    assert_exit(&output, 0);
    assert_eq!(stdout(&output), "cancelled username:echo@0.1.0\n");
}

#[test]
fn with_no_upload_in_flight_there_is_nothing_to_cancel() {
    let platform = StandIn::answering(|request| match request.path.as_str() {
        "/v1/account" => Reply::json(200, SESSION_ACCOUNT),
        _ => Reply::json(200, r#"{"uploads":[]}"#),
    });
    let folder = ModFolder::echo();
    let output = Tool::signed_in(platform.address()).run_in(folder.dir(), &["upload", "cancel"]);

    assert_exit(&output, 0);
    assert_eq!(
        stdout(&output),
        "nothing to cancel for username:echo@0.1.0\n"
    );
    assert!(
        !platform
            .heard()
            .iter()
            .any(|request| request.method == "POST")
    );
}

#[test]
fn an_upload_being_checked_cannot_be_cancelled_yet() {
    let platform = platform("checking", state_wrong());
    let output =
        Tool::signed_in(platform.address()).run(&["upload", "cancel", "username:echo@0.1.2"]);

    assert_exit(&output, 3);
    assert_eq!(stdout(&output), "retry username:echo@0.1.2\n");
    assert!(
        stderr(&output)
            .starts_with("error: the upload is checking; only an open upload can be cancelled\n"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn an_upload_that_ended_cannot_be_cancelled() {
    let platform = platform("refused", state_wrong());
    let output =
        Tool::signed_in(platform.address()).run(&["upload", "cancel", "username:echo@0.1.2"]);

    assert_exit(&output, 1);
    assert_eq!(stdout(&output), "refused username:echo@0.1.2\n");
    assert_eq!(
        stderr(&output),
        "error: the upload is refused; only an open upload can be cancelled\n"
    );
}

#[test]
fn a_name_that_is_not_a_mod_version_is_refused_without_a_call() {
    let platform = platform("open", Reply::json(200, &upload("abandoned")));
    let output = Tool::signed_in(platform.address()).run(&["upload", "cancel", "username:echo"]);

    assert_exit(&output, 1);
    assert!(
        stderr(&output).contains("is not a mod version"),
        "{}",
        stderr(&output)
    );
    assert!(platform.heard().is_empty());
}
