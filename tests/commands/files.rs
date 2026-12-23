use crate::mod_folder::{self, ModFolder};
use crate::stand_in::{Reply, StandIn};
use crate::{Tool, assert_exit, stderr, stdout};

#[test]
fn the_files_a_publish_would_send_are_shown_after_one_request_for_the_kinds() {
    let store = StandIn::answering(|_| Reply::json(200, ""));
    let address = store.address().to_string();
    let platform = StandIn::answering(move |request| mod_folder::platform(request, &address));
    let folder = ModFolder::echo();
    let output = Tool::signed_in(platform.address()).run_in(folder.dir(), &["mod", "files"]);
    assert_exit(&output, 0);
    let heard = platform.heard();
    let asked: Vec<(&str, &str)> = heard
        .iter()
        .map(|one| (one.method.as_str(), one.path.as_str()))
        .collect();
    assert_eq!(asked, [("GET", "/v1/mod-file-kinds")]);
    assert!(store.heard().is_empty());
    let shown = stderr(&output);
    assert!(shown.starts_with("would send "), "{shown}");
    let echo_server = mod_folder::hash_of("server component\n");
    assert!(
        shown.contains(&format!("  echo_server.wasm  17 B  {echo_server}\n")),
        "{shown}"
    );

    let published = Tool::signed_in(platform.address()).run_in(folder.dir(), &["mod", "publish"]);
    assert_exit(&published, 0);
    let opened = platform
        .heard()
        .into_iter()
        .find(|one| one.method == "POST" && one.path == "/v1/mod-uploads")
        .map(|one| one.body);
    let hash = stdout(&output);
    assert_eq!(hash.trim_end().len(), 64, "{hash}");
    assert!(
        opened.is_some_and(|body| body.contains(hash.trim_end())),
        "the hash shown is not the list hash a publish sends"
    );
}
