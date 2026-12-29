use crate::stand_in::{Reply, StandIn};
use crate::{ELSEWHERE, SESSION, TOKEN, Tool, assert_exit, refusal, shows_part_of, stderr, stdout};

const ACCOUNT: &str = r#"{"account":{"id":"0b0e","name":"Username","email":"username@example.invalid"},"author":{"handle":"username"},"token":null}"#;
const TOKEN_ACCOUNT: &str = r#"{"account":null,"author":{"handle":"username"},"token":{"label":"ci","ends_at":"2027-12-17T00:00:00Z"}}"#;
const ENDED: &str = "the session is unknown, ended or expired";

fn platform_pointing_at(identity: &str) -> StandIn {
    let signin = format!(r#"{{"address":"{identity}"}}"#);
    StandIn::answering(move |_| Reply::json(200, &signin))
}

#[test]
fn signing_in_without_a_terminal_is_refused_and_names_the_variable() {
    let platform = StandIn::answering(|_| Reply::json(500, ""));
    let output = Tool::new(platform.address()).run(&["account", "signin"]);
    assert_exit(&output, 1);
    assert!(
        stderr(&output).contains("IRONLARK_AUTHOR_TOKEN"),
        "{}",
        stderr(&output)
    );
    assert!(platform.heard().is_empty());
}

#[test]
fn a_configuration_without_a_platform_uses_the_built_in_one() {
    let output = Tool::without_platform().run(&["account", "show"]);
    assert_exit(&output, 1);
    assert!(
        stderr(&output).starts_with("error: not signed in to https://"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn a_platform_on_plain_http_away_from_the_loopback_is_refused() {
    let output = Tool::new("http://example.invalid").run(&["account", "show"]);
    assert_exit(&output, 1);
    assert!(stderr(&output).contains("use https"), "{}", stderr(&output));
}

#[test]
fn shown_as_the_session_it_prints_the_account_and_its_author() {
    let platform = StandIn::answering(|_| Reply::json(200, ACCOUNT));
    let output = Tool::signed_in(platform.address()).run(&["account", "show"]);
    assert_exit(&output, 0);
    assert_eq!(
        stdout(&output),
        "account  Username <username@example.invalid>\nauthor   username\n"
    );
    let heard = platform.heard();
    let [request] = heard.as_slice() else {
        panic!("heard {} requests", heard.len());
    };
    assert_eq!(request.method, "GET");
    assert_eq!(request.path, "/v1/account");
    assert_eq!(request.authorization, Some(format!("Bearer {SESSION}")));
}

#[test]
fn shown_as_the_session_without_an_author_it_says_there_is_none() {
    let platform = StandIn::answering(|_| {
        Reply::json(
            200,
            r#"{"account":{"id":"0b0e","name":"Username","email":"username@example.invalid"},"author":null,"token":null}"#,
        )
    });
    let output = Tool::signed_in(platform.address()).run(&["account", "show"]);
    assert_exit(&output, 0);
    assert!(
        stdout(&output).contains("author   none yet"),
        "{}",
        stdout(&output)
    );
}

#[test]
fn the_variable_outranks_a_stored_session() {
    let platform = StandIn::answering(|_| Reply::json(200, TOKEN_ACCOUNT));
    let output = Tool::signed_in(platform.address()).run_with_token(&["account", "show"], TOKEN);
    assert_exit(&output, 0);
    assert_eq!(
        stdout(&output),
        "author   username\ntoken    ci, ends 2027-12-17T00:00:00Z\n"
    );
    let heard = platform.heard();
    let [request] = heard.as_slice() else {
        panic!("heard {} requests", heard.len());
    };
    assert_eq!(request.authorization, Some(format!("Bearer {TOKEN}")));
}

#[test]
fn an_answer_of_the_wrong_shape_is_a_fault_of_the_platform() {
    let platform = StandIn::answering(|_| Reply::json(200, ACCOUNT));
    let output = Tool::new(platform.address()).run_with_token(&["account", "show"], TOKEN);
    assert_exit(&output, 2);
    assert!(
        stderr(&output).contains("read the answer of the platform"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn a_variable_that_is_not_a_token_is_refused_without_a_call() {
    let platform = StandIn::answering(|_| Reply::json(200, ACCOUNT));
    let output = Tool::signed_in(platform.address())
        .run_with_token(&["account", "show"], "ilk_author_not-a-token");
    assert_exit(&output, 1);
    assert!(
        stderr(&output).contains("IRONLARK_AUTHOR_TOKEN"),
        "{}",
        stderr(&output)
    );
    assert!(
        !stderr(&output).contains("not-a-token"),
        "{}",
        stderr(&output)
    );
    assert!(platform.heard().is_empty());
}

#[test]
fn an_ended_session_is_refused_in_the_platforms_words_with_the_next_step() {
    let platform = StandIn::answering(|_| Reply::json(401, &refusal(ENDED)));
    let output = Tool::signed_in(platform.address()).run(&["account", "show"]);
    assert_exit(&output, 1);
    assert_eq!(
        stderr(&output),
        format!("error: {ENDED}\n  sign in again with `ironlark-cli account signin`\n")
    );
}

#[test]
fn a_deleted_token_is_refused_and_the_variable_named() {
    let platform =
        StandIn::answering(|_| Reply::json(401, &refusal("the token was deleted or has ended")));
    let output = Tool::new(platform.address()).run_with_token(&["account", "show"], TOKEN);
    assert_exit(&output, 1);
    assert_eq!(
        stderr(&output),
        "error: the token was deleted or has ended\n  the token in IRONLARK_AUTHOR_TOKEN is not accepted\n"
    );
}

#[test]
fn a_refusal_without_the_platforms_words_still_names_the_next_step() {
    let platform = StandIn::answering(|_| Reply::json(401, ""));
    let output = Tool::signed_in(platform.address()).run(&["account", "show"]);
    assert_exit(&output, 1);
    assert_eq!(
        stderr(&output),
        format!(
            "error: the platform at {} refused the request with status 401\n  sign in again with `ironlark-cli account signin`\n",
            platform.address()
        )
    );
}

#[test]
fn a_platform_that_cannot_answer_now_says_so_in_its_words_and_may_be_retried() {
    let platform =
        StandIn::answering(|_| Reply::json(503, &refusal("the identity service did not answer")));
    let output = Tool::signed_in(platform.address()).run(&["account", "show"]);
    assert_exit(&output, 3);
    assert_eq!(
        stderr(&output),
        "error: the identity service did not answer (status 503)\n  a retry may succeed\n"
    );
}

#[test]
fn a_platform_that_cannot_be_reached_exits_3() {
    let gone = StandIn::hanging_up();
    let output = Tool::signed_in(gone.address()).run(&["account", "show"]);
    assert_exit(&output, 3);
}

#[test]
fn signing_out_ends_the_session_then_removes_it_and_keeps_the_other_platforms() {
    let identity = StandIn::answering(|_| Reply::json(204, ""));
    let platform = platform_pointing_at(identity.address());
    let tool = Tool::signed_in(platform.address());

    let output = tool.run(&["account", "signout"]);
    assert_exit(&output, 0);
    assert_eq!(
        stdout(&output),
        format!("signed out of {}\n", platform.address())
    );

    let heard = identity.heard();
    let [ended] = heard.as_slice() else {
        panic!("heard {} requests", heard.len());
    };
    assert_eq!(ended.method, "DELETE");
    assert_eq!(ended.path, "/self-service/logout/api");
    assert_eq!(ended.body, format!(r#"{{"session_token":"{SESSION}"}}"#));

    let kept = tool.signin_file();
    assert!(!kept.contains(platform.address()), "{kept}");
    assert!(kept.contains(ELSEWHERE), "{kept}");
    assert!(!tool.beside_config().exists());
}

#[test]
fn a_session_the_identity_service_no_longer_knows_is_removed() {
    let identity = StandIn::answering(|_| {
        Reply::json(
            403,
            r#"{"error":{"code":403,"reason":"The provided Ory Session Token could not be found, is invalid, or otherwise malformed."}}"#,
        )
    });
    let platform = platform_pointing_at(identity.address());
    let tool = Tool::signed_in(platform.address());
    let output = tool.run(&["account", "signout"]);
    assert_exit(&output, 0);
    assert!(!tool.signin_file().contains(SESSION));
}

#[test]
fn signing_out_without_an_answer_keeps_the_session_and_says_to_run_it_again() {
    let gone = StandIn::hanging_up();
    let failing = StandIn::answering(|_| Reply::json(500, ""));
    for identity in [gone.address(), failing.address()] {
        let platform = platform_pointing_at(identity);
        let tool = Tool::signed_in(platform.address());
        let output = tool.run(&["account", "signout"]);
        assert_exit(&output, 3);
        let said = stderr(&output);
        assert!(
            said.starts_with("error: the session was not ended, so it stays on this machine; run `ironlark-cli account signout` again: "),
            "{said}"
        );
        assert!(said.ends_with("\n  a retry may succeed\n"), "{said}");
        assert!(tool.signin_file().contains(SESSION));
    }
}

#[test]
fn signing_out_with_the_platform_unreachable_keeps_the_session() {
    let gone = StandIn::hanging_up();
    let tool = Tool::signed_in(gone.address());
    let output = tool.run(&["account", "signout"]);
    assert_exit(&output, 3);
    assert!(
        stderr(&output).contains("stays on this machine"),
        "{}",
        stderr(&output)
    );
    assert!(tool.signin_file().contains(SESSION));
}

#[test]
fn signing_out_when_not_signed_in_is_refused() {
    let platform = StandIn::answering(|_| Reply::json(500, ""));
    let output = Tool::new(platform.address()).run(&["account", "signout"]);
    assert_exit(&output, 1);
    assert!(
        stderr(&output).contains("not signed in"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn the_diagnostics_name_each_call_but_never_a_credential() {
    let identity = StandIn::answering(|_| Reply::json(204, ""));
    let signin = format!(r#"{{"address":"{}"}}"#, identity.address());
    let platform = StandIn::answering(move |request| match request.authorization.as_deref() {
        Some(bearer) if bearer.ends_with(TOKEN) => Reply::json(200, TOKEN_ACCOUNT),
        Some(_) => Reply::json(200, ACCOUNT),
        None => Reply::json(200, &signin),
    });
    let tool = Tool::signed_in(platform.address());
    let as_session = tool.run(&["-vvv", "account", "show"]);
    let as_token = tool.run_with_token(&["-vvv", "account", "show"], TOKEN);
    let signing_out = tool.run(&["-vvv", "account", "signout"]);
    for output in [as_session, as_token, signing_out] {
        assert_exit(&output, 0);
        let said = stderr(&output);
        assert!(said.contains("answered"), "{said}");
        assert!(!shows_part_of(&said, SESSION), "{said}");
        assert!(!shows_part_of(&said, TOKEN), "{said}");
    }
}

#[cfg(unix)]
#[test]
fn a_signin_file_other_users_can_open_is_refused_with_the_fix() {
    let platform = StandIn::answering(|_| Reply::json(200, ACCOUNT));
    let tool = Tool::signed_in(platform.address());
    tool.set_signin_mode(0o644);
    let output = tool.run(&["account", "show"]);
    assert_exit(&output, 1);
    assert!(stderr(&output).contains("chmod 600"), "{}", stderr(&output));
    assert!(platform.heard().is_empty());
}
