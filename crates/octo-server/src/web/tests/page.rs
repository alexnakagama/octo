use crate::web::routes::PAGE;

#[test]
fn page_sends_no_token() {
    assert!(!PAGE.contains("?t="), "the page still builds a token query");
    assert!(!PAGE.contains("token"), "the page still mentions a token");
    assert!(PAGE.contains("isn't paired"));
}

#[test]
fn page_never_parses_text_as_markup() {
    for sink in [
        "innerHTML",
        "outerHTML",
        "insertAdjacentHTML",
        "document.write",
    ] {
        assert!(!PAGE.contains(sink), "the page uses {sink}");
    }
}

#[test]
fn page_listens_for_events() {
    assert!(PAGE.contains(r#"EventSource("/api/events")"#));
    assert!(PAGE.contains(r#""/api/status""#));
}

#[test]
fn page_opens_the_linked_pane() {
    assert!(PAGE.contains(r"/^#pane=(\d+)$/.exec(location.hash)"));
    assert!(PAGE.contains("openLinked();"));
    assert!(PAGE.contains(r##"history.pushState(state, "", "#pane=" + row.id)"##));
    assert!(PAGE.contains(r#"key: "stop""#));
}

#[test]
fn page_deletes_an_agent() {
    assert!(PAGE.contains(r#""/api/panes/" + id + "/close""#));
    assert!(PAGE.contains("Delete agent? Tap again"));
    assert!(PAGE.contains("sheet.showModal()"));
    assert!(PAGE.contains("toast("));
}

#[test]
fn page_closes_the_view_on_back() {
    assert!(PAGE.contains(r#"addEventListener("popstate", closeView)"#));
    assert!(PAGE.contains(r#"event.key === "Escape") closeView();"#));
}

#[test]
fn page_tracks_the_visual_viewport() {
    assert!(PAGE.contains(r#"visualViewport.addEventListener("resize", fitView)"#));
    assert!(PAGE.contains("var(--vh, 100dvh)"));
    assert!(PAGE.contains("new output"));
}

#[test]
fn page_grows_the_reply_box() {
    assert!(PAGE.contains("growInput(row)"));
    assert!(PAGE.contains(r#"aria-label", "Send""#));
}

#[test]
fn page_sends_quick_replies() {
    assert!(PAGE.contains("status.quick_replies"));
    assert!(PAGE.contains("post(id, row, { text })"));
}

#[test]
fn page_shows_the_context_gauge() {
    assert!(PAGE.contains("pane.context"));
    assert!(PAGE.contains(r#""/compact""#));
    assert!(PAGE.contains("Compact?"));
}

#[test]
fn page_shows_a_menu_whatever_the_state() {
    // The server decides which states may have one; the second question of
    // a prompt comes up while the pane is idle.
    assert!(PAGE.contains("row.menu = pane.menu;"));
}
