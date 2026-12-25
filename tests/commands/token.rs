use crate::stand_in::{Reply, StandIn};
use crate::{SESSION, TOKEN, Tool, assert_exit, coded, refusal, shows_part_of, stderr, stdout};

#[test]
fn a_token_is_printed_alone_on_standard_output_and_shown_once_on_standard_error() {
    let made = format!(r#"{{"token":"{TOKEN}","label":"ci","ends_at":"2027-12-17T00:00:00Z"}}"#);
    let platform = StandIn::answering(move |_| Reply::json(201, &made));
    let output = Tool::signed_in(platform.address()).run(&["token", "create", "--label", "ci"]);
    assert_exit(&output, 0);
    assert_eq!(stdout(&output), format!("{TOKEN}\n"));
    assert!(
        stderr(&output).contains("shown once"),
        "{}",
        stderr(&output)
    );
    let heard = platform.heard();
    let [request] = heard.as_slice() else {
        panic!("heard {} requests", heard.len());
    };
    assert_eq!(request.method, "POST");
    assert_eq!(request.path, "/v1/tokens");
    assert_eq!(request.authorization, Some(format!("Bearer {SESSION}")));
    assert_eq!(request.body, r#"{"label":"ci"}"#);
}

#[test]
fn a_refusal_to_make_a_token_is_printed_in_the_platforms_words() {
    let platform =
        StandIn::answering(|_| Reply::json(409, &refusal("the author holds too many live tokens")));
    let output = Tool::signed_in(platform.address()).run(&["token", "create", "--label", "ci"]);
    assert_exit(&output, 1);
    assert_eq!(
        stderr(&output),
        "error: the author holds too many live tokens\n"
    );
}

#[test]
fn the_diagnostics_never_carry_the_token_made() {
    let made = format!(r#"{{"token":"{TOKEN}","label":"ci","ends_at":"2027-12-17T00:00:00Z"}}"#);
    let platform = StandIn::answering(move |_| Reply::json(201, &made));
    let output =
        Tool::signed_in(platform.address()).run(&["-vvv", "token", "create", "--label", "ci"]);
    assert_exit(&output, 0);
    assert_eq!(stdout(&output), format!("{TOKEN}\n"));
    let said = stderr(&output);
    assert!(said.contains("answered"), "{said}");
    assert!(!shows_part_of(&said, TOKEN), "{said}");
    assert!(!shows_part_of(&said, SESSION), "{said}");
}

#[test]
fn a_label_outside_the_rule_is_refused_without_a_call() {
    let platform = StandIn::answering(|_| Reply::json(204, ""));
    let tool = Tool::signed_in(platform.address());
    let too_long = "a".repeat(41);
    for malformed in ["CI", "c_i", too_long.as_str()] {
        let output = tool.run(&["token", "create", "--label", malformed]);
        assert_exit(&output, 1);
        let output = tool.run(&["token", "delete", malformed]);
        assert_exit(&output, 1);
    }
    assert!(platform.heard().is_empty());
}

#[test]
fn the_list_shows_label_made_ends_and_last_used() {
    let platform = StandIn::answering(|_| {
        Reply::json(
            200,
            r#"{"tokens":[
                {"label":"ci","last_four":"beef","created_at":"2026-12-17T10:00:00Z","ends_at":"2027-12-17T10:00:00Z","last_used_on":"2026-12-17"},
                {"label":"release-build","last_four":"0a1c","created_at":"2026-12-16T09:00:00Z","ends_at":"2027-12-16T09:00:00Z","last_used_on":null}
            ]}"#,
        )
    });
    let output = Tool::signed_in(platform.address()).run(&["token", "list"]);
    assert_exit(&output, 0);
    assert_eq!(
        stdout(&output),
        "LABEL          LAST FOUR  MADE                  ENDS                  LAST USED\n\
         ci             beef       2026-12-17T10:00:00Z  2027-12-17T10:00:00Z  2026-12-17\n\
         release-build  0a1c       2026-12-16T09:00:00Z  2027-12-16T09:00:00Z  never\n"
    );
    let heard = platform.heard();
    let [request] = heard.as_slice() else {
        panic!("heard {} requests", heard.len());
    };
    assert_eq!(request.method, "GET");
    assert_eq!(request.path, "/v1/tokens");
}

#[test]
fn an_empty_list_is_the_headings_alone_and_says_so_on_standard_error() {
    let platform = StandIn::answering(|_| Reply::json(200, r#"{"tokens":[]}"#));
    let output = Tool::signed_in(platform.address()).run(&["token", "list"]);
    assert_exit(&output, 0);
    assert_eq!(stdout(&output), "LABEL  LAST FOUR  MADE  ENDS  LAST USED\n");
    assert_eq!(stderr(&output), "no live tokens\n");
}

#[test]
fn deleting_a_token_names_it_in_the_route() {
    let platform = StandIn::answering(|_| Reply::json(204, ""));
    let output = Tool::signed_in(platform.address()).run(&["token", "delete", "ci"]);
    assert_exit(&output, 0);
    assert_eq!(stdout(&output), "token ci deleted\n");
    let heard = platform.heard();
    let [request] = heard.as_slice() else {
        panic!("heard {} requests", heard.len());
    };
    assert_eq!(request.method, "DELETE");
    assert_eq!(request.path, "/v1/tokens/ci");
    assert_eq!(request.authorization, Some(format!("Bearer {SESSION}")));
}

#[test]
fn deleting_a_token_that_is_not_live_is_refused_in_the_platforms_words() {
    let platform =
        StandIn::answering(|_| Reply::json(404, &refusal("no live token has the label ci")));
    let output = Tool::signed_in(platform.address()).run(&["token", "delete", "ci"]);
    assert_exit(&output, 1);
    assert_eq!(stderr(&output), "error: no live token has the label ci\n");
}

#[test]
fn with_only_the_variable_set_every_token_command_is_refused_and_says_why() {
    let platform = StandIn::answering(|_| Reply::json(200, r#"{"tokens":[]}"#));
    let tool = Tool::new(platform.address());
    for args in [
        ["token", "create", "--label", "ci"].as_slice(),
        ["token", "list"].as_slice(),
        ["token", "delete", "ci"].as_slice(),
    ] {
        let output = tool.run_with_token(args, TOKEN);
        assert_exit(&output, 1);
        assert!(
            stderr(&output).contains("cannot manage authors or tokens"),
            "{}",
            stderr(&output)
        );
    }
    assert!(platform.heard().is_empty());
}

#[test]
fn a_platform_that_cannot_be_reached_or_fails_exits_3() {
    let gone = StandIn::hanging_up();
    let output = Tool::signed_in(gone.address()).run(&["token", "list"]);
    assert_exit(&output, 3);

    let failing = StandIn::answering(|_| Reply::json(503, ""));
    let output = Tool::signed_in(failing.address()).run(&["token", "list"]);
    assert_exit(&output, 3);
    assert_eq!(
        stderr(&output),
        format!(
            "error: the platform at {} failed with status 503\n  a retry may succeed\n",
            failing.address()
        )
    );
}

#[test]
fn a_platform_limiting_requests_may_be_retried_after_the_wait_it_names() {
    let platform = StandIn::answering(|_| {
        Reply::json(429, &refusal("too many requests")).with_header("retry-after", "30")
    });
    let output = Tool::signed_in(platform.address()).run(&["token", "list"]);
    assert_exit(&output, 3);
    assert_eq!(
        stderr(&output),
        "error: too many requests; wait 30 seconds\n  a retry may succeed\n"
    );
}

#[test]
fn a_platform_that_redirects_names_the_address_to_set() {
    let platform = StandIn::answering(|_| {
        Reply::json(308, "").with_header("location", "https://platform.example.invalid/v1/tokens")
    });
    let output = Tool::signed_in(platform.address()).run(&["token", "list"]);
    assert_exit(&output, 1);
    assert_eq!(
        stderr(&output),
        format!(
            "error: the platform at {} redirected to https://platform.example.invalid/v1/tokens; set `platform` to that address\n",
            platform.address()
        )
    );
}

#[test]
fn deleting_a_token_answered_no_such_token_is_told_how_to_list_them() {
    let answer = coded("no_such_token", "no live token is labelled `ci`");
    let platform = StandIn::answering(move |_| Reply::json(404, &answer));
    let output = Tool::signed_in(platform.address()).run(&["token", "delete", "ci"]);
    assert_exit(&output, 1);
    assert_eq!(
        stderr(&output),
        "error: no live token has that label; list them with `ironlark-cli token list`\n  no live token is labelled `ci`\n"
    );
}

#[test]
fn a_token_that_ended_or_expired_tells_how_to_make_a_new_one() {
    for (code, told) in [
        ("token_ended", "was ended"),
        ("token_expired", "is past its end"),
    ] {
        let answer = coded(code, "token `ci` of author `username` has ended");
        let platform = StandIn::answering(move |_| Reply::json(401, &answer));
        let output = Tool::new(platform.address()).run_with_token(&["account", "show"], TOKEN);
        assert_exit(&output, 1);
        assert_eq!(
            stderr(&output),
            format!(
                "error: the token in IRONLARK_AUTHOR_TOKEN {told}; make a new token with `ironlark-cli token create`\n  token `ci` of author `username` has ended\n"
            ),
            "{code}"
        );
    }
}

#[test]
fn a_limit_on_live_tokens_asks_for_a_retry() {
    let answer = coded(
        "live_tokens_at_limit",
        "an author holds at most 20 live tokens",
    );
    let platform = StandIn::answering(move |_| Reply::json(409, &answer));
    let output = Tool::signed_in(platform.address()).run(&["token", "create", "--label", "ci"]);
    assert_exit(&output, 3);
    assert_eq!(
        stderr(&output),
        "error: your author holds as many live tokens as it may; delete one with `ironlark-cli token delete <label>`, then make a new one\n  an author holds at most 20 live tokens\n  a retry may succeed\n"
    );
}
