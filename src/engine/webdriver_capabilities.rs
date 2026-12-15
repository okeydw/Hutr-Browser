use super::{Browser, DriverTimeouts, PageLoadStrategy, PromptBehavior};
use crate::model::{Config, ProfileRuntime};
use anyhow::{bail, ensure, Context, Result};
use serde_json::{json, Map, Value};
use uuid::Uuid;

fn platform(runtime: ProfileRuntime) -> &'static str {
    match runtime {
        ProfileRuntime::Isolated => "linux",
        ProfileRuntime::Local if cfg!(target_os = "macos") => "mac",
        ProfileRuntime::Local => std::env::consts::OS,
    }
}

#[derive(Clone, Copy, Debug)]
struct Version {
    parts: [u32; 4],
    len: usize,
}

impl Version {
    fn parse(value: &str) -> Option<Self> {
        let mut parts = [0; 4];
        let mut len = 0;
        for token in value.split('.') {
            if token.is_empty() || !token.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            *parts.get_mut(len)? = token.parse().ok()?;
            len += 1;
        }
        Some(Self { parts, len })
    }
}

#[derive(Clone, Copy, Debug)]
enum Comparison {
    Equal,
    Greater,
    Less,
    AtLeast,
    AtMost,
}

#[derive(Clone, Copy, Debug)]
struct Constraint(Comparison, Version);

impl Constraint {
    fn parse(value: &str) -> Option<Self> {
        let text = value.trim();
        for (prefix, op) in [
            (">=", Comparison::AtLeast),
            ("<=", Comparison::AtMost),
            (">", Comparison::Greater),
            ("<", Comparison::Less),
            ("", Comparison::Equal),
        ] {
            if let Some(number) = text.strip_prefix(prefix) {
                return Some(Self(op, Version::parse(number.trim_start())?));
            }
        }
        None
    }

    fn accepts(self, actual: Version) -> bool {
        let expected = &self.1.parts[..self.1.len];
        let received = &actual.parts[..self.1.len];
        match self.0 {
            Comparison::Equal => received == expected,
            Comparison::Greater => received > expected,
            Comparison::Less => received < expected,
            Comparison::AtLeast => received >= expected,
            Comparison::AtMost => received <= expected,
        }
    }
}

#[derive(Default, Clone, Copy, Debug)]
struct Options {
    profile: Option<Uuid>,
    platform_local: Option<bool>,
    platform_isolated: Option<bool>,
    version: Option<Constraint>,
    timeouts: DriverTimeouts,
    strategy: PageLoadStrategy,
    behavior: PromptBehavior,
    strict_file: bool,
    unsupported: bool,
}

impl Options {
    fn apply(mut self, fields: &Map<String, Value>) -> Result<Self> {
        for (name, value) in fields {
            let text = || {
                value
                    .as_str()
                    .with_context(|| format!("{name} должен быть строкой"))
            };
            let flag = || {
                value
                    .as_bool()
                    .with_context(|| format!("{name} должен быть логическим значением"))
            };
            match name.as_str() {
                "browserName" => self.unsupported |= text()? != "chrome",
                "platformName" => {
                    let requested = text()?;
                    self.platform_local = Some(requested == platform(ProfileRuntime::Local));
                    self.platform_isolated = Some(requested == platform(ProfileRuntime::Isolated));
                }
                "browserVersion" => {
                    self.version = Constraint::parse(text()?);
                    self.unsupported |= self.version.is_none();
                }
                "hutr:profileId" => {
                    self.profile =
                        Some(text()?.parse().context("hutr:profileId должен быть UUID")?);
                }
                "strictFileInteractability" => self.strict_file = flag()?,
                "setWindowRect" => self.unsupported |= !flag()?,
                "acceptInsecureCerts" | "webSocketUrl" => self.unsupported |= flag()?,
                "pageLoadStrategy" => {
                    self.strategy = serde_json::from_value(value.clone())
                        .context("pageLoadStrategy принимает normal, eager или none")?;
                }
                "unhandledPromptBehavior" => {
                    self.behavior = serde_json::from_value(value.clone())
                        .context("Некорректное значение unhandledPromptBehavior")?;
                }
                "timeouts" => self.timeouts = self.timeouts.updated(value)?,
                "se:remoteUrl" => {
                    text()?;
                }
                "goog:chromeOptions" => {
                    self.unsupported |= !value.as_object().is_some_and(|options| {
                        options.iter().all(|(key, val)| {
                            matches!(key.as_str(), "args" | "extensions")
                                && val.as_array().is_some_and(Vec::is_empty)
                        })
                    });
                }
                _ => self.unsupported = true,
            }
        }
        Ok(self)
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct DriverChoice {
    pub profile: Uuid,
    pub runtime: ProfileRuntime,
    pub timeouts: DriverTimeouts,
    pub strategy: PageLoadStrategy,
    pub behavior: PromptBehavior,
    pub strict_file: bool,
    version: Option<Constraint>,
}

impl DriverChoice {
    pub fn response(&self, id: Uuid, version: &str) -> Value {
        json!({"sessionId":id, "capabilities":{
            "browserName":"chrome", "browserVersion":version, "platformName":platform(self.runtime),
            "setWindowRect":true, "pageLoadStrategy":self.strategy,
            "unhandledPromptBehavior":self.behavior, "timeouts":self.timeouts.as_json(),
            "strictFileInteractability":self.strict_file,
            "acceptInsecureCerts":false, "hutr:profileId":self.profile, "hutr:runtime":self.runtime
        }})
    }
}

pub(crate) struct DriverRequest {
    options: Vec<Options>,
}

impl DriverRequest {
    pub fn parse(body: &Value) -> Result<Self> {
        let caps = body["capabilities"]
            .as_object()
            .context("Требуется объект capabilities")?;
        let empty = Map::new();
        let always = match caps.get("alwaysMatch") {
            Some(Value::Object(value)) => value,
            None => &empty,
            _ => bail!("alwaysMatch должен быть объектом"),
        };
        let common = Options::default().apply(always)?;
        let default = [json!({})];
        let choices = match caps.get("firstMatch") {
            Some(Value::Array(values)) if !values.is_empty() => values.as_slice(),
            None => &default,
            _ => bail!("firstMatch должен быть непустым массивом"),
        };
        let mut options = Vec::new();
        for choice in choices {
            let choice = choice
                .as_object()
                .context("Элемент firstMatch должен быть объектом")?;
            ensure!(
                !choice.keys().any(|key| always.contains_key(key)),
                "Ключ дублируется в alwaysMatch и firstMatch"
            );
            let candidate = common.apply(choice)?;
            if !candidate.unsupported && candidate.profile.is_some() {
                options.push(candidate);
            }
        }
        Ok(Self { options })
    }

    pub fn resolve(self, config: &Config) -> DriverPlan {
        let choices = self
            .options
            .into_iter()
            .filter_map(|option| {
                let profile = option.profile?;
                let runtime = config.profiles.get(&profile)?.settings.runtime;
                let allowed = match runtime {
                    ProfileRuntime::Local => option.platform_local,
                    ProfileRuntime::Isolated => option.platform_isolated,
                };
                if allowed == Some(false) || config.archived_at.contains_key(&profile) {
                    return None;
                }
                Some(DriverChoice {
                    profile,
                    runtime,
                    version: option.version,
                    timeouts: option.timeouts,
                    strategy: option.strategy,
                    behavior: option.behavior,
                    strict_file: option.strict_file,
                })
            })
            .collect();
        DriverPlan { choices }
    }
}

pub(crate) struct DriverPlan {
    choices: Vec<DriverChoice>,
}

impl DriverPlan {
    pub fn first(&self) -> Option<DriverChoice> {
        self.choices.first().copied()
    }

    pub fn select(
        &mut self,
        runtime: ProfileRuntime,
        actual: &str,
    ) -> Result<Option<DriverChoice>> {
        let version =
            Version::parse(actual).context("Chromium вернул неизвестный формат версии")?;
        self.choices.retain(|candidate| {
            candidate.runtime != runtime || candidate.version.is_none_or(|v| v.accepts(version))
        });
        Ok(self.first())
    }
}

impl Browser {
    pub(crate) async fn product_version(&self) -> Result<String> {
        let info = self.cdp.call(None, "Browser.getVersion", json!({})).await?;
        let (_, version) = info["product"]
            .as_str()
            .and_then(|s| s.split_once('/'))
            .context("Chromium не сообщил версию движка")?;
        Ok(version.to_owned())
    }
}

#[cfg(test)]
#[path = "../../tests/unit/webdriver_capabilities.rs"]
mod tests;
