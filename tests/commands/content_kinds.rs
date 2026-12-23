use crate::stand_in::{Reply, StandIn};
use crate::{SESSION, TOKEN, Tool, assert_exit, coded, stderr, stdout};

const STATEMENT: &str = "this records on your account that you, its holder, are an adult; the tool has no command to take it back, and it allows no content kind by itself\n";

const FIND_OUT: &str =
    "it may or may not have happened; `ironlark-cli account show` says what the account holds now";

/// An account change as a test runs it.
struct Change {
    args: [&'static str; 3],
    /// What `unfinished` names.
    subject: &'static str,
    /// What a refusal of a token names.
    command: &'static str,
}

const CHANGES: [Change; 3] = [
    Change {
        args: ["account", "state-age", "--yes"],
        subject: "account state-age",
        command: "ironlark-cli account state-age",
    },
    Change {
        args: ["account", "allow-content-kind", "adult"],
        subject: "account allow-content-kind adult",
        command: "ironlark-cli account allow-content-kind",
    },
    Change {
        args: ["account", "block-content-kind", "adult"],
        subject: "account block-content-kind adult",
        command: "ironlark-cli account block-content-kind",
    },
];

#[test]
fn stating_the_age_with_yes_says_what_it_records_and_prints_the_verdict() {
    let platform = StandIn::answering(|_| Reply::json(200, r#"{"age_basis":"stated"}"#));
    let output = Tool::signed_in(platform.address()).run(&["account", "state-age", "--yes"]);
    assert_exit(&output, 0);
    assert_eq!(stderr(&output), STATEMENT);
    assert_eq!(stdout(&output), "stated: adult\n");
    let heard = platform.heard();
    assert_eq!(heard.len(), 1);
    assert!(heard.iter().all(|one| one.method == "POST"
        && one.path == "/v1/account/age-statement"
        && one.authorization.as_deref() == Some(format!("Bearer {SESSION}").as_str())));
}

#[test]
fn stating_the_age_where_no_question_can_be_asked_says_why_and_sends_nothing() {
    let platform = StandIn::answering(|_| Reply::json(200, r#"{"age_basis":"stated"}"#));
    let tool = Tool::signed_in(platform.address());
    let output = tool.run(&["account", "state-age"]);
    assert_exit(&output, 1);
    assert_eq!(stdout(&output), "nothing changed\n");
    assert_eq!(
        stderr(&output),
        format!(
            "{STATEMENT}error: no question can be asked here: `--no-input` was given; to state it without one, run `ironlark-cli account state-age --yes`\n"
        )
    );
    assert!(platform.heard().is_empty());
}

#[test]
fn allowing_and_blocking_a_kind_send_it_and_print_what_the_account_allows() {
    for (args, path, answer, printed) in [
        (
            ["account", "allow-content-kind", "adult"],
            "/v1/account/allow-content-kind",
            r#"{"allowed_content_kinds":["adult"]}"#,
            "allows adult\n",
        ),
        (
            ["account", "block-content-kind", "adult"],
            "/v1/account/block-content-kind",
            r#"{"allowed_content_kinds":[]}"#,
            "allows no content kind\n",
        ),
    ] {
        let platform = StandIn::answering(move |_| Reply::json(200, answer));
        let output = Tool::signed_in(platform.address()).run(&args);
        assert_exit(&output, 0);
        assert_eq!(stderr(&output), "");
        assert_eq!(stdout(&output), printed);
        let heard = platform.heard();
        assert_eq!(heard.len(), 1);
        assert!(heard.iter().all(|one| one.method == "POST"
            && one.path == path
            && one.body == r#"{"content_kind":"adult"}"#
            && one.authorization.as_deref() == Some(format!("Bearer {SESSION}").as_str())));
    }
}

#[test]
fn a_kind_this_tool_does_not_know_is_sent_and_printed_as_its_word() {
    let platform = StandIn::answering(|_| {
        Reply::json(200, r#"{"allowed_content_kinds":["adult","violence"]}"#)
    });
    let output =
        Tool::signed_in(platform.address()).run(&["account", "allow-content-kind", "violence"]);
    assert_exit(&output, 0);
    assert_eq!(stdout(&output), "allows adult, violence\n");
    assert!(
        platform
            .heard()
            .iter()
            .all(|one| one.body == r#"{"content_kind":"violence"}"#)
    );
}

#[test]
fn a_refused_kind_changes_nothing_and_says_what_to_do() {
    for (code, message, told) in [
        (
            "age_basis_missing",
            "the content kind adult needs an age basis",
            "state your age first with `ironlark-cli account state-age`, then run this command again",
        ),
        (
            "content_kind_unknown",
            "the content kinds are adult",
            "the platform does not know that content kind; use one of the kinds it names below",
        ),
    ] {
        let answer = coded(code, message);
        let platform = StandIn::answering(move |_| Reply::json(409, &answer));
        let output =
            Tool::signed_in(platform.address()).run(&["account", "allow-content-kind", "banana"]);
        assert_exit(&output, 1);
        assert_eq!(stdout(&output), "nothing changed\n", "{code}");
        assert_eq!(stderr(&output), format!("error: {told}\n  {message}\n"));
    }
}

#[test]
fn a_wait_the_platform_asks_for_is_a_retry_and_exits_3() {
    let answer = coded(
        "requests_at_limit",
        "this account made 1200 requests this hour",
    );
    let platform = StandIn::answering(move |_| Reply::json(429, &answer));
    let tool = Tool::signed_in(platform.address());
    for change in CHANGES {
        let output = tool.run(&change.args);
        assert_exit(&output, 3);
        assert_eq!(stdout(&output), format!("retry {}\n", change.subject));
        assert!(
            stderr(&output).ends_with("a retry may succeed\n"),
            "{}",
            stderr(&output)
        );
    }
}

#[test]
fn a_change_with_no_word_of_what_happened_is_unfinished_and_says_how_to_find_out() {
    let failing = StandIn::answering(|_| Reply::json(502, "{}"));
    let gone = StandIn::hanging_up();
    for platform in [&failing, &gone] {
        let tool = Tool::signed_in(platform.address());
        for change in CHANGES {
            let output = tool.run(&change.args);
            assert_exit(&output, 3);
            assert_eq!(stdout(&output), format!("unfinished {}\n", change.subject));
            assert!(stderr(&output).contains(FIND_OUT), "{}", stderr(&output));
        }
    }
}

#[test]
fn a_token_alone_is_refused_on_each_before_any_request() {
    let platform = StandIn::answering(|_| Reply::json(200, "{}"));
    for change in CHANGES {
        let output = Tool::new(platform.address()).run_with_token(&change.args, TOKEN);
        assert_exit(&output, 1);
        assert_eq!(stdout(&output), "nothing changed\n");
        assert!(
            stderr(&output).ends_with(&format!(
                "error: `{}` needs a signed-in account; a token may only publish and fetch; sign in with `ironlark-cli account signin`\n",
                change.command
            )),
            "{}",
            stderr(&output)
        );
    }
    assert!(platform.heard().is_empty());
}

#[test]
fn account_show_prints_the_age_basis_and_the_allowed_kinds_when_the_platform_names_them() {
    for (answer, lines) in [
        (
            r#"{"account":{"name":"Username","email":"username@example.invalid"},"author":{"handle":"username"},"age_basis":"stated","allowed_content_kinds":["adult"]}"#,
            "\nage      stated\nallows   adult",
        ),
        (
            r#"{"account":{"name":"Username","email":"username@example.invalid"},"author":{"handle":"username"},"age_basis":null,"allowed_content_kinds":[]}"#,
            "\nage      not stated\nallows   no content kind",
        ),
        (
            r#"{"account":{"name":"Username","email":"username@example.invalid"},"author":{"handle":"username"}}"#,
            "",
        ),
    ] {
        let platform = StandIn::answering(move |_| Reply::json(200, answer));
        let output = Tool::signed_in(platform.address()).run(&["account", "show"]);
        assert_exit(&output, 0);
        assert_eq!(
            stdout(&output),
            format!("account  Username <username@example.invalid>\nauthor   username{lines}\n")
        );
    }

    let platform = StandIn::answering(|_| {
        Reply::json(
            200,
            r#"{"author":{"handle":"username"},"token":{"label":"ci","ends_at":"2099-01-01T00:00:00Z"},"age_basis":"stated","allowed_content_kinds":["adult","violence"]}"#,
        )
    });
    let output = Tool::new(platform.address()).run_with_token(&["account", "show"], TOKEN);
    assert_exit(&output, 0);
    assert_eq!(
        stdout(&output),
        "author   username\ntoken    ci, ends 2099-01-01T00:00:00Z\nage      stated\nallows   adult, violence\n"
    );
}

#[test]
fn a_version_with_a_kind_the_account_does_not_allow_places_nothing_and_says_how_to_allow_it() {
    for (kinds, told) in [
        (
            r#"["adult"]"#,
            "mirren:echo@0.1.4: has the content kind adult, which this account does not allow; allow it with `ironlark-cli account allow-content-kind adult`\n",
        ),
        (
            r#"["adult","violence"]"#,
            "mirren:echo@0.1.4: has the content kinds adult, violence, and this account does not allow one or more of them; allow each with `ironlark-cli account allow-content-kind <kind>`\n",
        ),
    ] {
        let plan = format!(
            r#"{{"hashes_per_address_request":256,"addresses_end_at":"2099-01-01T00:00:00Z","items":[{{"wanted":{{"mod_id":"mirren:echo","version":null}},"code":"content_kind_not_allowed","version":"0.1.4","content_kinds":{kinds}}}]}}"#
        );
        let platform = StandIn::answering(move |_| Reply::json(200, &plan));
        let tool = Tool::signed_in(platform.address());
        let content = tool.content();
        let output = tool.run(&[
            "mod",
            "fetch",
            "mirren:echo",
            "--content",
            &content.to_string_lossy(),
        ]);
        assert_exit(&output, 1);
        assert!(stderr(&output).starts_with(told), "{}", stderr(&output));
        assert!(
            stderr(&output).contains(
                "error: nothing was placed; this account does not allow a content kind of that version"
            ),
            "{}",
            stderr(&output)
        );
        assert!(!stderr(&output).contains("correct or remove"));
        assert_eq!(stdout(&output), "nothing placed\n");
    }
}
