use super::*;

fn open(dialogs: &Dialogs, session: &str, kind: &str, message: &str) {
    dialogs.observe(
        &json!({"method":"Page.javascriptDialogOpening","sessionId":session,
        "params":{"type":kind,"message":message,"defaultPrompt":"Initial"}}),
    );
}

#[test]
fn prompts_are_scoped_to_the_attached_tab() {
    let dialogs = Dialogs::new(PromptBehavior::default());
    open(&dialogs, "A", "prompt", "First");
    open(&dialogs, "B", "alert", "Second");
    dialogs.set_text("A", "Test".into()).unwrap();
    assert!(dialogs.set_text("B", "Wrong".into()).is_err());
    assert_eq!(dialogs.current("A").unwrap().text, "Test");
    dialogs.observe(&json!({"method":"Target.detachedFromTarget","params":{"sessionId":"B"}}));
    assert!(dialogs.current("B").is_none());
    assert_eq!(dialogs.current("A").unwrap().message, "First");
    dialogs.observe(&json!({"method":"Page.javascriptDialogClosed","sessionId":"A"}));
    assert!(dialogs.current("A").is_none());
    assert!(dialogs.set_text("A", "Expired".into()).is_err());
}

#[tokio::test]
async fn acknowledging_a_response_does_not_remove_a_new_prompt() -> Result<()> {
    let (cdp, mut pipe) = Cdp::channel();
    let dialogs = cdp
        .dialogs
        .get_or_init(|| Dialogs::new(PromptBehavior::DismissNotify));
    open(dialogs, "A", "prompt", "First");
    dialogs.set_text("A", "Écho".into())?;
    let responder = async {
        let bytes = pipe.recv().await.unwrap();
        let body: Value = serde_json::from_slice(bytes.strip_suffix(&[0]).unwrap()).unwrap();
        assert_eq!(body["sessionId"], "A");
        assert_eq!(body["params"], json!({"accept":true,"promptText":"Écho"}));
        cdp.receive(json!({"method":"Page.javascriptDialogClosed","sessionId":"A"}));
        open(dialogs, "A", "prompt", "Second");
        cdp.receive(json!({"id":body["id"],"result":{}}));
    };
    let (result, _) = tokio::join!(dialogs.handle(&cdp, "A", AlertCommand::Accept), responder);
    result?;
    let next = dialogs.current("A").unwrap();
    assert_eq!(next.message, "Second");
    assert_eq!(next.text, "Initial");
    Ok(())
}

#[test]
fn prompt_behavior_defaults_and_supported_values() {
    assert_eq!(json!(PromptBehavior::default()), "dismiss and notify");
    for name in [
        "ignore",
        "accept",
        "dismiss",
        "accept and notify",
        "dismiss and notify",
    ] {
        let behavior: PromptBehavior = serde_json::from_value(json!(name)).unwrap();
        assert_eq!(json!(behavior), name);
    }
    assert!(serde_json::from_value::<PromptBehavior>(json!("always")).is_err());
}
