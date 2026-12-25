use crate::stand_in::{Reply, StandIn};
use crate::{SESSION, TOKEN, Tool, assert_exit, coded, stderr, stdout};

const ACTS: [&str; 2] = ["offer", "stop-offering"];

fn changed(standing: &str, taken: Option<&str>) -> Reply {
    let taken = taken.map_or_else(|| "null".to_string(), |taken| format!("\"{taken}\""));
    Reply::json(
        200,
        &format!(
            r#"{{"mod_id":"username:echo","version":"0.1.2","offering":"stopped","standing":"{standing}","content_kinds":[],"taken_without_number":{taken}}}"#
        ),
    )
}

fn answering(reply: Reply) -> StandIn {
    StandIn::answering(move |_| reply.clone())
}

#[test]
fn stopping_and_offering_print_what_a_fetch_now_takes_and_the_verdict() {
    let platform = answering(changed("clear", Some("0.1.1")));
    let tool = Tool::signed_in(platform.address());
    for (act, done) in [("stop-offering", "stopped offering"), ("offer", "offered")] {
        let output = tool.run(&["mod", act, "username:echo@0.1.2"]);
        assert_exit(&output, 0);
        assert_eq!(
            stderr(&output),
            "a fetch without a number now takes 0.1.1\n"
        );
        assert_eq!(stdout(&output), format!("{done} username:echo@0.1.2\n"));
    }
    let heard = platform.heard();
    let paths: Vec<&str> = heard.iter().map(|one| one.path.as_str()).collect();
    assert_eq!(
        paths,
        ["/v1/mod-versions/stop-offering", "/v1/mod-versions/offer"]
    );
    for one in &heard {
        assert_eq!(one.body, r#"{"mod_id":"username:echo","version":"0.1.2"}"#);
        assert_eq!(
            one.authorization.as_deref(),
            Some(format!("Bearer {SESSION}").as_str())
        );
    }
}

#[test]
fn no_version_left_to_take_and_a_withdrawn_version_are_said() {
    let platform = answering(changed("withdrawn", None));
    let output =
        Tool::signed_in(platform.address()).run(&["mod", "stop-offering", "username:echo@0.1.2"]);
    assert_exit(&output, 0);
    assert_eq!(
        stderr(&output),
        "a fetch without a number now finds no version of username:echo\nusername:echo@0.1.2 is withdrawn by staff; nobody can fetch it, whatever its offering\n"
    );
}

#[test]
fn a_refusal_the_author_can_act_on_changes_nothing_and_exits_1() {
    for (code, message, told) in [
        (
            "offering_unchanged",
            "username:echo@0.1.2 is not offered",
            "the version is already as asked; nothing to change",
        ),
        (
            "author_ended",
            "this author was ended by staff; its versions cannot be changed",
            "staff ended your author; its versions can no longer be changed",
        ),
        (
            "no_such_version",
            "username:echo@0.1.9 is not a version of your author",
            "your author has no such version; check the id and the version",
        ),
    ] {
        let answer = coded(code, message);
        let platform = StandIn::answering(move |_| Reply::json(409, &answer));
        let tool = Tool::signed_in(platform.address());
        for act in ACTS {
            let output = tool.run(&["mod", act, "username:echo@0.1.2"]);
            assert_exit(&output, 1);
            assert_eq!(stdout(&output), "nothing changed\n", "{act} {code}");
            assert_eq!(
                stderr(&output),
                format!("error: {told}\n  {message}\n"),
                "{act} {code}"
            );
        }
    }
}

#[test]
fn a_wait_the_platform_asks_for_is_a_retry_and_exits_3() {
    for (status, code, message) in [
        (
            429,
            "requests_at_limit",
            "this account made 1200 requests this hour",
        ),
        (
            503,
            "permission_unanswered",
            "the permission service did not answer",
        ),
    ] {
        let answer = coded(code, message);
        let platform = StandIn::answering(move |_| Reply::json(status, &answer));
        let tool = Tool::signed_in(platform.address());
        for act in ACTS {
            let output = tool.run(&["mod", act, "username:echo@0.1.2"]);
            assert_exit(&output, 3);
            assert_eq!(
                stdout(&output),
                "retry username:echo@0.1.2\n",
                "{act} {code}"
            );
            let told = stderr(&output);
            assert!(
                told.contains(&format!("\n  {message}"))
                    && told.ends_with("\n  a retry may succeed\n"),
                "{told}"
            );
        }
    }
}

#[test]
fn a_failure_with_no_word_of_what_happened_is_unfinished_and_says_how_to_find_out() {
    let failing = StandIn::answering(|_| Reply::json(500, "{}"));
    let gone = StandIn::hanging_up();
    for platform in [&failing, &gone] {
        let tool = Tool::signed_in(platform.address());
        for act in ACTS {
            let output = tool.run(&["mod", act, "username:echo@0.1.2"]);
            assert_exit(&output, 3);
            assert_eq!(stdout(&output), "unfinished username:echo@0.1.2\n");
            assert!(
                stderr(&output).contains(&format!("it may or may not have happened; run `ironlark-cli mod {act} username:echo@0.1.2` again: a refusal that it is already so means it happened")),
                "{}",
                stderr(&output)
            );
        }
    }
}

#[test]
fn a_token_alone_is_refused_before_any_request_and_the_session_wins_over_it() {
    let platform = answering(changed("clear", Some("0.1.1")));
    for act in ACTS {
        let output = Tool::new(platform.address())
            .run_with_token(&["mod", act, "username:echo@0.1.2"], TOKEN);
        assert_exit(&output, 1);
        assert_eq!(stdout(&output), "nothing changed\n");
        assert_eq!(
            stderr(&output),
            format!(
                "error: `ironlark-cli mod {act}` needs a signed-in account; a token may only publish and fetch; sign in with `ironlark-cli account signin`\n"
            )
        );
    }
    assert!(platform.heard().is_empty());

    let output = Tool::signed_in(platform.address())
        .run_with_token(&["mod", "offer", "username:echo@0.1.2"], TOKEN);
    assert_exit(&output, 0);
    let heard = platform.heard();
    assert_eq!(heard.len(), 1);
    assert_eq!(
        heard.first().and_then(|one| one.authorization.as_deref()),
        Some(format!("Bearer {SESSION}").as_str())
    );
}

#[test]
fn an_id_without_a_version_or_not_an_id_is_refused_before_any_request() {
    let platform = answering(changed("clear", Some("0.1.1")));
    let tool = Tool::signed_in(platform.address());
    for (id, told) in [
        (
            "username:echo",
            "error: name the version: <author:name@version>\n  at username:echo\n",
        ),
        (
            "echo@0.1.2",
            "error: `echo@0.1.2` is not a version's id: write <author>:<name>@<version>\n",
        ),
    ] {
        let output = tool.run(&["mod", "offer", id]);
        assert_exit(&output, 1);
        assert_eq!(stdout(&output), "nothing changed\n");
        assert_eq!(stderr(&output), told);
    }
    assert!(platform.heard().is_empty());
}

#[test]
fn a_retry_says_when_the_platform_said_when() {
    let answer = coded(
        "requests_at_limit",
        "this account made 1200 requests this hour",
    );
    let platform =
        StandIn::answering(move |_| Reply::json(429, &answer).with_header("retry-after", "120"));
    let output = Tool::signed_in(platform.address()).run(&["mod", "offer", "username:echo@0.1.2"]);
    assert_exit(&output, 3);
    assert_eq!(stdout(&output), "retry username:echo@0.1.2\n");
    assert!(
        stderr(&output).contains("this account made 1200 requests this hour; wait 120 seconds"),
        "{}",
        stderr(&output)
    );
}
