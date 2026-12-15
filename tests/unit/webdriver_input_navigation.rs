use super::*;

#[test]
fn submitted_form_tracks_the_gap_before_the_load_begins() {
    let mut load = Loading::default();
    let frame = json!({"frameId":"main", "disposition":"currentTab","reason":"formSubmissionPost"});
    load.observe("Page.frameRequestedNavigation", &frame, false);
    assert!(load.requested.contains("main"));
    load.observe("Page.frameStartedLoading", &frame, false);
    load.observe("Page.frameClearedScheduledNavigation", &frame, false);
    assert!(load.requested.is_empty());
    assert!(load.frames.contains_key("main"));
    load.observe("Page.frameStoppedLoading", &frame, false);
    assert!(load.frames.is_empty());
}

#[test]
fn canceled_and_new_tab_link_do_not_block_the_source() {
    let mut load = Loading::default();
    let frame = json!({"frameId":"main","disposition":"currentTab"});
    load.observe("Page.frameRequestedNavigation", &frame, false);
    load.observe("Page.frameClearedScheduledNavigation", &frame, false);
    load.observe(
        "Page.frameRequestedNavigation",
        &json!({"frameId":"main","disposition":"newTab"}),
        false,
    );
    assert!(!load.started && load.requested.is_empty() && load.frames.is_empty());
}

#[test]
fn eager_uses_the_committed_loader_in_the_selected_tab() {
    let monitor = Monitor::default();
    monitor.configure(PageLoadStrategy::Eager);
    let action = monitor.start("A");
    let send = |session, method, params| {
        monitor.observe(&json!({"sessionId":session,"method":method,"params":params}))
    };
    send("B", "Page.frameStartedLoading", json!({"frameId":"other"}));
    assert!(!action.state.borrow().started);
    send("A", "Page.frameStartedLoading", json!({"frameId":"sub"}));
    send(
        "A",
        "Page.frameNavigated",
        json!({"frame":{"id":"sub","loaderId":"new","parentId":"main"}}),
    );
    for (tab, loader) in [("A", "previous"), ("B", "new")] {
        send(
            tab,
            "Page.lifecycleEvent",
            json!({"name":"DOMContentLoaded","frameId":"sub","loaderId":loader}),
        );
        assert_eq!(action.state.borrow().frames.len(), 1);
    }
    send(
        "A",
        "Page.lifecycleEvent",
        json!({"name":"DOMContentLoaded","frameId":"sub","loaderId":"new"}),
    );
    assert!(action.state.borrow().frames.is_empty());
}

#[test]
fn normal_waits_for_stop_and_discards_detached_frames() {
    let mut load = Loading::default();
    load.observe("Page.frameStartedLoading", &json!({"frameId":"a"}), false);
    load.observe("Page.frameStartedLoading", &json!({"frameId":"b"}), false);
    load.observe("Page.frameDetached", &json!({"frameId":"b"}), false);
    load.observe(
        "Page.frameNavigated",
        &json!({"frame":{"id":"a","loaderId":"page"}}),
        false,
    );
    load.observe(
        "Page.lifecycleEvent",
        &json!({"name":"DOMContentLoaded","frameId":"a","loaderId":"page"}),
        false,
    );
    load.observe(
        "Page.navigatedWithinDocument",
        &json!({"frameId":"a"}),
        false,
    );
    assert_eq!(load.frames.len(), 1);
    load.observe("Page.frameStoppedLoading", &json!({"frameId":"a"}), false);
    assert!(load.frames.is_empty());
}
