use super::*;

impl Prompt {
    pub(crate) fn approve_fixture(&self) -> Result<()> {
        let mut vault = Vault {
            db: Database::new(),
            key: DatabaseKey::new(),
            revision: vec![],
        };
        let id = {
            let mut root = vault.db.root_mut();
            let mut row = root.add_entry();
            row.set_unprotected("URL", "https://example.test");
            row.set_protected("UserName", "sample-user");
            row.set_protected("Password", "sample-pass");
            row.set_unprotected(SCOPE, self.profile.to_string());
            row.id()
        };
        self.approve(&vault, id)
    }
}

#[test]
fn site_and_profile_must_match() {
    let profile = Uuid::new_v4();
    let origin = "https://example.test";
    assert!(eligible("https://example.test/login", "", origin, profile));
    assert!(eligible(
        "https://EXAMPLE.test:443",
        &profile.to_string(),
        origin,
        profile
    ));
    for url in [
        "http://example.test",
        "https://example.test:444",
        "https://example.test.other.test",
        "https://accounts.example.test",
        "https://x@example.test",
        "file:///example.test",
    ] {
        assert!(!eligible(url, "", origin, profile));
    }
    assert!(!eligible(origin, "broken", origin, profile));
    assert!(!eligible(
        origin,
        &Uuid::new_v4().to_string(),
        origin,
        profile
    ));
}

#[tokio::test]
async fn manual_extension_lifetime_and_authentication() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let hub = Hub::default();
    let profile = Uuid::new_v4();
    let bridge = start(dir.path(), profile, Some(&hub)).await?.unwrap();
    let folder = crate::chromium_prefs::search_extension(dir.path(), &Default::default(), &[])?;
    let manifest: Value = serde_json::from_slice(&fs::read(folder.join("manifest.json"))?)?;
    assert_eq!(
        manifest["permissions"],
        json!(["search", "activeTab", "scripting"])
    );
    assert!(manifest.get("content_scripts").is_none());
    assert!(manifest.get("web_accessible_resources").is_none());
    let channel = &bridge._channel;
    let client = reqwest::Client::builder().no_proxy().build()?;
    let origin = format!(
        "chrome-extension://{}",
        crate::chromium_prefs::SESSION_EXTENSION_ID
    );
    let id = Uuid::new_v4();
    let request = || {
        client.post(format!("http://{}/prompt", channel.host)).json(
            &json!({"origin":"https://example.test","id":id,"action":"update","fields":"none"}),
        )
    };
    assert_eq!(
        request().header("origin", &origin).send().await?.status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        request()
            .header("origin", "https://example.test")
            .header("authorization", &channel.auth)
            .send()
            .await?
            .status(),
        StatusCode::FORBIDDEN
    );
    assert!(hub.take().is_none());
    assert_eq!(
        request()
            .header("origin", &origin)
            .header("authorization", &channel.auth)
            .send()
            .await?
            .status(),
        StatusCode::ACCEPTED
    );
    let prompt = hub.take().unwrap();
    assert!(prompt.active());
    assert_eq!(prompt.profile, profile);
    let cancel_request = |request_id: Uuid| {
        client
            .post(format!("http://{}/cancel", channel.host))
            .header("origin", &origin)
            .header("authorization", &channel.auth)
            .json(&request_id)
    };
    assert_eq!(
        cancel_request(Uuid::new_v4()).send().await?.status(),
        StatusCode::GONE
    );
    assert!(prompt.active());
    assert_eq!(
        cancel_request(id).send().await?.status(),
        StatusCode::NO_CONTENT
    );
    assert!(!prompt.active());
    channel
        .begin(Request {
            id: Uuid::new_v4(),
            origin: "https://example.test".into(),
            fields: Fields::Login,
            action: Action::Fill,
        })
        .unwrap();
    let prompt = hub.take().unwrap();
    drop(bridge);
    assert!(!prompt.active());
    assert!(!folder.join("keeper.json").exists());
    assert!(start(dir.path(), profile, None).await?.is_none());
    Ok(())
}

#[tokio::test]
async fn approval_is_scoped_encrypted_and_single_use() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let profile = Uuid::new_v4();
    let hub = Hub::default();
    let bridge = start(dir.path(), profile, Some(&hub)).await?.unwrap();
    let channel = &bridge._channel;
    let origin = "https://example.test";
    let mut vault = Vault {
        db: Database::new(),
        key: DatabaseKey::new(),
        revision: vec![],
    };
    let entry = {
        let mut root = vault.db.root_mut();
        let mut row = root.add_entry();
        row.set_unprotected("URL", origin);
        row.set_protected("UserName", "sample-user");
        row.set_protected("Password", "sample-pass");
        row.set_unprotected(SCOPE, profile.to_string());
        row.id()
    };
    for (fields, expected) in [
        (Fields::Login, ("sample-user", "sample-pass")),
        (Fields::Username, ("sample-user", "")),
        (Fields::Password, ("", "sample-pass")),
    ] {
        let id = Uuid::new_v4();
        channel
            .begin(Request {
                id,
                fields,
                origin: origin.into(),
                action: Action::Fill,
            })
            .unwrap();
        let prompt = hub.take().unwrap();
        assert_eq!(channel.poll(id).unwrap(), json!({"waiting":true}));
        prompt.approve(&vault, entry)?;
        assert!(prompt.approve(&vault, entry).is_err());
        assert!(channel.poll(Uuid::new_v4()).is_err());
        let reply = channel.poll(id).unwrap();
        assert!(channel.poll(id).is_err());
        assert!(!reply.to_string().contains("sample-"));
        let iv = STANDARD.decode(reply["iv"].as_str().unwrap())?;
        let mut data = STANDARD.decode(reply["data"].as_str().unwrap())?;
        let clear = channel
            .key
            .open_in_place(
                Nonce::try_assume_unique_for_key(&iv).unwrap(),
                Aad::from(format!("{id}|{origin}").as_bytes()),
                &mut data,
            )
            .unwrap();
        assert_eq!(serde_json::from_slice::<Value>(clear)?, json!(expected));
    }
    let id = Uuid::new_v4();
    channel
        .begin(Request {
            id,
            fields: Fields::Login,
            origin: "https://other.test".into(),
            action: Action::Fill,
        })
        .unwrap();
    let prompt = hub.take().unwrap();
    assert!(prompt.approve(&vault, entry).is_err());
    drop(prompt);
    assert!(channel.poll(id).is_err());
    Ok(())
}
