use crate::stand_in::{Reply, StandIn};
use crate::{SESSION, TOKEN, Tool, assert_exit, coded, refusal, stderr, stdout};

#[test]
fn creating_an_author_claims_the_handle() {
    let platform = StandIn::answering(|_| Reply::json(201, r#"{"handle":"username"}"#));
    let output = Tool::signed_in(platform.address()).run(&["author", "create", "username"]);
    assert_exit(&output, 0);
    assert_eq!(stdout(&output), "author username created\n");
    let heard = platform.heard();
    let [request] = heard.as_slice() else {
        panic!("heard {} requests", heard.len());
    };
    assert_eq!(request.method, "POST");
    assert_eq!(request.path, "/v1/author");
    assert_eq!(request.authorization, Some(format!("Bearer {SESSION}")));
    assert_eq!(request.body, r#"{"handle":"username"}"#);
}

#[test]
fn a_handle_outside_the_rule_is_refused_without_a_call() {
    let platform = StandIn::answering(|_| Reply::json(201, r#"{"handle":"username"}"#));
    let tool = Tool::signed_in(platform.address());
    for malformed in ["Username", "ab", "user--name"] {
        let output = tool.run(&["author", "create", malformed]);
        assert_exit(&output, 1);
        assert!(stderr(&output).contains("handle"), "{}", stderr(&output));
    }
    assert!(platform.heard().is_empty());
}

#[test]
fn a_refusal_of_the_platform_is_printed_in_its_words() {
    let platform = StandIn::answering(|_| Reply::json(409, &refusal("the handle is taken")));
    let output = Tool::signed_in(platform.address()).run(&["author", "create", "username"]);
    assert_exit(&output, 1);
    assert_eq!(stderr(&output), "error: the handle is taken\n");
}

#[test]
fn with_only_the_variable_set_it_is_refused_and_says_why() {
    let platform = StandIn::answering(|_| Reply::json(201, r#"{"handle":"username"}"#));
    let output =
        Tool::new(platform.address()).run_with_token(&["author", "create", "username"], TOKEN);
    assert_exit(&output, 1);
    assert!(
        stderr(&output).contains("cannot manage authors or tokens"),
        "{}",
        stderr(&output)
    );
    assert!(platform.heard().is_empty());
}

#[test]
fn a_platform_that_cannot_be_reached_exits_3() {
    let gone = StandIn::hanging_up();
    let output = Tool::signed_in(gone.address()).run(&["author", "create", "username"]);
    assert_exit(&output, 3);
}

#[test]
fn each_coded_refusal_of_a_handle_is_told_in_the_tools_words_and_the_platforms() {
    for (code, message, told) in [
        (
            "handle_taken",
            "`username` is taken",
            "another account holds that handle; choose another with `ironlark-cli author create <handle>`",
        ),
        (
            "handle_reserved",
            "`ironlark` is reserved",
            "the platform keeps that handle; choose another with `ironlark-cli author create <handle>`",
        ),
        (
            "author_exists",
            "this account already holds an author",
            "this account already holds an author; see it with `ironlark-cli account show`",
        ),
    ] {
        let answer = coded(code, message);
        let platform = StandIn::answering(move |_| Reply::json(409, &answer));
        let output = Tool::signed_in(platform.address()).run(&["author", "create", "username"]);
        assert_exit(&output, 1);
        assert_eq!(
            stderr(&output),
            format!("error: {told}\n  {message}\n"),
            "{code}"
        );
    }
}
