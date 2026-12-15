use crate::model::web_url;
use anyhow::{anyhow, ensure, Context, Result};
use reqwest::{
    header::{HeaderName, HeaderValue},
    Method,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    net::SocketAddr,
    time::{Duration, Instant},
};
use uuid::Uuid;

const RESPONSE_LIMIT: usize = 1024 * 1024;

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EditorRequest {
    pub profile_id: Option<Uuid>,
    pub method: String,
    pub url: String,
    #[serde(default)]
    pub headers: Vec<[String; 2]>,
    pub body: Option<String>,
}

pub type Variables = BTreeMap<String, String>;

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestCollection {
    pub name: String,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub shared_profiles: BTreeSet<Uuid>,
    #[serde(default)]
    pub variables: Variables,
    #[serde(default)]
    pub secret_names: BTreeSet<String>,
}

impl RequestCollection {
    pub fn validate(&self) -> Result<()> {
        validate_name(&self.name)?;
        ensure!(self.variables.len() + self.secret_names.len() <= 32, "В коллекции доступно до 32 переменных");
        for (name, value) in &self.variables {
            ensure!(valid_variable(name), "Некорректное имя переменной");
            ensure!(value.len() <= 8192, "Значение переменной превышает 8 КиБ");
            ensure!(!self.secret_names.contains(name), "Переменная {name} уже объявлена секретной");
        }
        ensure!(self.secret_names.iter().all(|name| valid_variable(name)), "Некорректное имя секрета");
        Ok(())
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedRequest {
    pub name: String,
    pub collection_id: Uuid,
    pub request: EditorRequest,
}

impl SavedRequest {
    pub fn validate(&self, collection: &RequestCollection) -> Result<()> {
        validate_name(&self.name)?;
        for [name, value] in &self.request.headers {
            if matches!(name.trim().to_ascii_lowercase().as_str(),
                "authorization" | "proxy-authorization" | "cookie" | "api-key" | "x-api-key" | "x-auth-token" | "x-access-token") {
                let value = value.trim();
                let reference = value.split_once(' ').map_or(value, |(prefix, rest)| {
                    if prefix.eq_ignore_ascii_case("bearer") || prefix.eq_ignore_ascii_case("basic") { rest.trim() } else { value }
                });
                let secret = reference.strip_prefix("{{").and_then(|value| value.strip_suffix("}}"));
                ensure!(secret.is_some_and(|key| collection.secret_names.contains(key)),
                    "Заголовок {name} сохраняется только как ссылка на секрет из коллекции");
            }
        }
        let dummy_secrets = collection.secret_names.iter().map(|name| (name.clone(), "hutr-secret".to_string())).collect();
        let request = self.request.clone().expand(collection, &dummy_secrets)?;
        request.validate_shape()?;
        web_url(request.url.trim()).map_err(|_| anyhow!("Шаблон должен давать HTTP(S) URL без учётных данных"))?;
        for [name, value] in request.headers {
            parse_header(&name, &value)?;
        }
        Ok(())
    }
}

fn validate_name(name: &str) -> Result<()> {
    ensure!(!name.trim().is_empty() && name.chars().count() <= 100, "Укажите название длиной до 100 символов");
    Ok(())
}

pub(crate) fn valid_variable(name: &str) -> bool {
    !name.is_empty() && name.len() <= 64 && name.bytes().enumerate().all(|(index, value)| {
        value.is_ascii_alphabetic() || value == b'_' || (index > 0 && value.is_ascii_digit())
    })
}

fn expand_text(mut text: &str, collection: &RequestCollection, secrets: &Variables) -> Result<String> {
    let mut result = String::with_capacity(text.len());
    while let Some((prefix, rest)) = text.split_once("{{") {
        result.push_str(prefix);
        let (name, remainder) = rest.split_once("}}").context("Закройте переменную символами }}")?;
        ensure!(valid_variable(name), "Имя переменной должно состоять из латинских букв, цифр и подчёркивания");
        let value = if collection.secret_names.contains(name) {
            secrets.get(name).filter(|value| !value.is_empty())
        } else {
            collection.variables.get(name)
        };
        result.push_str(value.with_context(|| format!("Укажите значение переменной {name}"))?);
        ensure!(result.len() <= RESPONSE_LIMIT, "Значение после подстановки превышает 1 МиБ");
        text = remainder;
    }
    result.push_str(text);
    ensure!(result.len() <= RESPONSE_LIMIT, "Значение после подстановки превышает 1 МиБ");
    Ok(result)
}

impl EditorRequest {
    pub fn expand(mut self, collection: &RequestCollection, secrets: &Variables) -> Result<Self> {
        ensure!(secrets.iter().all(|(name, value)| collection.secret_names.contains(name) && value.len() <= 8192),
            "Передайте только секреты этой коллекции длиной до 8 КиБ");
        self.validate_shape()?;
        self.url = expand_text(&self.url, collection, secrets)?;
        for [_, value] in &mut self.headers {
            *value = expand_text(value, collection, secrets)?;
        }
        self.body = self.body.map(|body| expand_text(&body, collection, secrets)).transpose()?;
        Ok(self)
    }

    pub fn validate_shape(&self) -> Result<Method> {
        let method = self.method.parse::<Method>().map_err(|_| anyhow!("Некорректный HTTP-метод"))?;
        ensure!(matches!(method, Method::GET | Method::HEAD | Method::POST | Method::PUT | Method::PATCH | Method::DELETE | Method::OPTIONS),
            "Неподдерживаемый HTTP-метод");
        ensure!(self.headers.len() <= 64, "Можно отправить не больше 64 заголовков");
        if let Some(body) = self.body.as_ref().filter(|body| !body.is_empty()) {
            ensure!(!matches!(method, Method::GET | Method::HEAD), "GET и HEAD отправляются без тела");
            ensure!(body.len() <= RESPONSE_LIMIT, "Тело запроса превышает 1 МиБ");
        }
        Ok(method)
    }
}

fn parse_header(name: &str, value: &str) -> Result<(HeaderName, HeaderValue)> {
    let name = name.trim().parse::<HeaderName>().context("Некорректное имя HTTP-заголовка")?;
    ensure!(
        !matches!(name.as_str(), "connection" | "content-length" | "expect" | "host" | "proxy-authorization" | "proxy-connection" | "te" | "trailer" | "transfer-encoding" | "upgrade"),
        "Заголовок {name} управляется сетевым клиентом"
    );
    let value = HeaderValue::from_str(value.trim()).context("Некорректное значение HTTP-заголовка")?;
    Ok((name, value))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EditorResponse {
    pub status: u16,
    pub duration_ms: u128,
    headers: Vec<[String; 2]>,
    body: String,
    truncated: bool,
    valid_utf8: bool,
}

pub async fn send(request: EditorRequest, gateway: Option<SocketAddr>) -> Result<EditorResponse> {
    let url = web_url(request.url.trim()).map_err(|_| anyhow!("Укажите HTTP(S) URL без учётных данных"))?;
    let method = request.validate_shape()?;
    let mut builder = reqwest::Client::builder().no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(20));
    if let Some(gateway) = gateway {
        builder = builder.proxy(reqwest::Proxy::all(format!("http://{gateway}"))?);
    }
    let client = builder.build()?;
    let mut outgoing = client.request(method, url);
    for [name, value] in request.headers {
        let (name, value) = parse_header(&name, &value)?;
        outgoing = outgoing.header(name, value);
    }
    if let Some(body) = request.body.filter(|body| !body.is_empty()) {
        outgoing = outgoing.body(body);
    }
    let start = Instant::now();
    let mut response = outgoing.send().await.map_err(reqwest::Error::without_url)?;
    let status = response.status().as_u16();
    let headers = response.headers().iter().map(|(name, value)| [
        name.to_string(),
        String::from_utf8_lossy(value.as_bytes()).into_owned(),
    ]).collect();
    let mut data = Vec::new();
    let mut truncated = false;
    while let Some(chunk) = response.chunk().await.map_err(reqwest::Error::without_url)? {
        let available = RESPONSE_LIMIT - data.len();
        data.extend_from_slice(&chunk[..available.min(chunk.len())]);
        if chunk.len() > available {
            truncated = true;
            break;
        }
    }

    Ok(EditorResponse {
        status,
        duration_ms: start.elapsed().as_millis(),
        headers,
        valid_utf8: std::str::from_utf8(&data).is_ok(),
        body: String::from_utf8_lossy(&data).into_owned(),
        truncated,
    })
}
