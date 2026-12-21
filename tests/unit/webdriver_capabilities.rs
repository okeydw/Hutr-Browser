use super::*;
use hutr_core::model::{Profile, ProfileSettings};

fn profile(config: &mut Config, runtime: ProfileRuntime) -> Uuid {
    let id = Uuid::new_v4();
    config.profiles.insert(
        id,
        Profile {
            name: "QA".into(),
            preset_id: None,
            settings: ProfileSettings {
                runtime,
                ..Default::default()
            },
            password_lock: None,
            disposable: false,
            icon: None,
            icon_color: None,
        },
    );
    id
}

#[test]
fn numeric_version_constraints_use_requested_precision() {
    let actual = Version::parse("156.0.8090.10").unwrap();
    for spec in [
        "156",
        "156.0",
        "156.0.8090",
        "156.0.8090.10",
        "> 99",
        ">=156",
        "<=156.0",
        "<157",
        ">156.0.8090.9",
    ] {
        assert!(Constraint::parse(spec).unwrap().accepts(actual), "{spec}");
    }
    for spec in [
        "15",
        "156.1",
        "156.0.8090.1",
        ">156",
        "<156.0",
        ">=157",
        "<=99",
        "<156.0.8090.9",
    ] {
        assert!(!Constraint::parse(spec).unwrap().accepts(actual), "{spec}");
    }
    for spec in [
        "",
        "latest",
        ">= ",
        "1.2.3.4.5",
        "1..2",
        "1.",
        "-1",
        "1.2beta",
        "4294967296",
        ">=1 <3",
    ] {
        assert!(Constraint::parse(spec).is_none(), "{spec}");
    }
}

#[test]
fn every_alternative_is_validated_before_start() {
    let id = Uuid::new_v4();
    for invalid in [
        json!({"platformName": 42}),
        json!({"browserVersion": false}),
        json!({"timeouts":{"implicit":-1}}),
        json!({"hutr:profileId":"invalid"}),
        json!({"acceptInsecureCerts":0}),
        json!({"browserName":"chrome"}),
        json!({"unhandledPromptBehavior":"no"}),
        json!({"pageLoadStrategy":"fast"}),
        json!(null),
    ] {
        let body = json!({"capabilities":{"alwaysMatch":{"browserName":"chrome"},
            "firstMatch":[{"hutr:profileId":id}, invalid]}});
        assert!(DriverRequest::parse(&body).is_err(), "{body}");
    }
}

#[test]
fn first_compatible_choice_supplies_all_settings() -> Result<()> {
    let mut config = Config::default();
    let id = profile(&mut config, ProfileRuntime::Isolated);
    let request = DriverRequest::parse(&json!({"capabilities":{
        "alwaysMatch":{"hutr:profileId":id, "browserName":"chrome", "timeouts":{"implicit":220}},
        "firstMatch":[
            {"platformName":"windows"},
            {"browserVersion":"<120","unhandledPromptBehavior":"accept"},
            {"platformName":"linux","browserVersion":">=155","pageLoadStrategy":"eager","unhandledPromptBehavior":"ignore"},
            {"pageLoadStrategy":"none"}
        ]
    }}))?;
    let mut plan = request.resolve(&config);
    let choice = plan.select(ProfileRuntime::Isolated, "155.0.1.1")?.unwrap();
    let sid = Uuid::new_v4();
    let body = choice.response(sid, "155.0.1.1");
    assert_eq!(body["sessionId"], json!(sid));
    let caps = &body["capabilities"];
    assert_eq!(caps["browserVersion"], "155.0.1.1");
    assert_eq!(caps["platformName"], "linux");
    assert_eq!(caps["hutr:profileId"], json!(id));
    assert_eq!(caps["timeouts"]["implicit"], 220);
    assert_eq!(caps["pageLoadStrategy"], "eager");
    assert_eq!(caps["unhandledPromptBehavior"], "ignore");
    Ok(())
}

#[test]
fn versions_are_matched_independently_per_runtime() -> Result<()> {
    let mut config = Config::default();
    let local = profile(&mut config, ProfileRuntime::Local);
    let archived = profile(&mut config, ProfileRuntime::Isolated);
    config.archived_at.insert(archived, 100);
    let guest = profile(&mut config, ProfileRuntime::Isolated);
    let request = DriverRequest::parse(&json!({"capabilities":{"firstMatch":[
        {"hutr:profileId":archived},
        {"hutr:profileId":local,"platformName":"missing"},
        {"hutr:profileId":guest,"acceptInsecureCerts":true},
        {"hutr:profileId":local,"browserVersion":"155"},
        {"hutr:profileId":guest,"browserVersion":"155"},
        {"hutr:profileId":local,"browserVersion":"156"}
    ]}}))?;
    let mut plan = request.resolve(&config);
    assert_eq!(plan.first().unwrap().profile, local);
    assert_eq!(
        plan.select(ProfileRuntime::Local, "156.0.1.2")?
            .unwrap()
            .profile,
        guest
    );
    assert_eq!(
        plan.select(ProfileRuntime::Isolated, "155.0.1.2")?
            .unwrap()
            .profile,
        guest
    );
    assert!(plan.select(ProfileRuntime::Isolated, "invalid").is_err());
    Ok(())
}
