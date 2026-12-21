use crate::error::CoreError;
use base64::{engine::general_purpose::STANDARD, Engine};
use hutr_sdk::{CookieFormat, CookieRecord};
use serde_json::{json, Value};

const MAX_COOKIES: usize = 5_000;
const MAX_COOKIE_SIZE: usize = 8_192;

pub fn parse_cookies_auto(raw: &str) -> Result<Vec<CookieRecord>, CoreError> {
    let trimmed = raw.trim().trim_start_matches('\u{feff}');
    if trimmed.is_empty() {
        return Err(CoreError::InvalidCookie("Список куки пуст".into()));
    }
    if trimmed.starts_with('[') || trimmed.starts_with('{') {
        return parse_cookies_json(trimmed);
    }
    if !trimmed.contains('\t') && !trimmed.contains('\n') && trimmed.len() >= 16 {
        if let Ok(decoded) = STANDARD.decode(trimmed) {
            if let Ok(text) = String::from_utf8(decoded) {
                let inner = text.trim();
                if inner.starts_with('[') || inner.starts_with('{') {
                    return parse_cookies_json(inner);
                }
                if inner.contains('\t') {
                    return parse_cookies_netscape(inner);
                }
            }
        }
    }
    parse_cookies_netscape(trimmed)
}

pub fn parse_cookies_json(raw: &str) -> Result<Vec<CookieRecord>, CoreError> {
    let value: Value = serde_json::from_str(raw)
        .map_err(|e| CoreError::InvalidCookie(format!("Некорректный JSON куки: {e}")))?;
    let list = match value {
        Value::Array(items) => items,
        Value::Object(mut map) => {
            if let Some(Value::Array(items)) = map.remove("cookies") {
                items
            } else {
                vec![Value::Object(map)]
            }
        }
        _ => return Err(CoreError::InvalidCookie("Ожидается JSON-массив или объект куки".into())),
    };
    if list.len() > MAX_COOKIES {
        return Err(CoreError::InvalidCookie(format!("Слишком много куки (максимум {MAX_COOKIES})")));
    }
    let mut result = Vec::with_capacity(list.len());
    for (idx, item) in list.into_iter().enumerate() {
        result.push(normalize_cookie_value(&item).map_err(|e| {
            CoreError::InvalidCookie(format!("Запись #{}: {e}", idx + 1))
        })?);
    }
    Ok(result)
}

pub fn parse_cookies_netscape(raw: &str) -> Result<Vec<CookieRecord>, CoreError> {
    let mut result = Vec::new();
    for (idx, line) in raw.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let (http_only, body) = if let Some(rest) = trimmed.strip_prefix("#HttpOnly_") {
            (true, rest)
        } else if trimmed.starts_with('#') {
            continue;
        } else {
            (false, trimmed)
        };
        let cols: Vec<&str> = body.split('\t').collect();
        if cols.len() != 7 {
            return Err(CoreError::InvalidCookie(format!(
                "Строка {}: ожидается 7 столбцов Netscape через табуляцию",
                idx + 1
            )));
        }
        let domain = cols[0].trim();
        let path = cols[2].trim();
        let secure = cols[3].trim().eq_ignore_ascii_case("true");
        let expires_raw = cols[4].trim().parse::<f64>().unwrap_or(0.0);
        let name = cols[5];
        let value = cols[6];
        if domain.is_empty() || !path.starts_with('/') || name.is_empty() {
            return Err(CoreError::InvalidCookie(format!(
                "Строка {}: некорректные поля домена, пути или имени",
                idx + 1
            )));
        }
        if name.len() + value.len() > MAX_COOKIE_SIZE {
            return Err(CoreError::InvalidCookie(format!(
                "Строка {}: размер куки превышает лимит",
                idx + 1
            )));
        }
        result.push(CookieRecord {
            name: name.to_owned(),
            value: value.to_owned(),
            url: None,
            domain: Some(domain.to_owned()),
            path: Some(path.to_owned()),
            secure,
            http_only,
            expires: (expires_raw > 0.0).then_some(expires_raw),
            same_site: None,
        });
        if result.len() > MAX_COOKIES {
            return Err(CoreError::InvalidCookie(format!("Слишком много куки (максимум {MAX_COOKIES})")));
        }
    }
    if result.is_empty() {
        return Err(CoreError::InvalidCookie("В файле Netscape не найдено куки".into()));
    }
    Ok(result)
}

pub fn normalize_cookie_value(input: &Value) -> Result<CookieRecord, CoreError> {
    let name = input["name"]
        .as_str()
        .ok_or_else(|| CoreError::InvalidCookie("Нет имени".into()))?;
    let value = input["value"]
        .as_str()
        .ok_or_else(|| CoreError::InvalidCookie("Нет значения".into()))?;
    if name.is_empty() || name.len() + value.len() > MAX_COOKIE_SIZE {
        return Err(CoreError::InvalidCookie("Недопустимый размер куки".into()));
    }
    let (url, domain, path) = if let Some(u) = input["url"].as_str().filter(|s| !s.is_empty()) {
        let parsed = crate::model::web_url(u)
            .map_err(|e| CoreError::InvalidCookie(e.to_string()))?;
        (Some(parsed.as_str().to_owned()), None, None)
    } else {
        let domain = input["domain"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| CoreError::InvalidCookie("Нет URL или домена".into()))?;
        let path = input["path"].as_str().unwrap_or("/");
        if !path.starts_with('/') {
            return Err(CoreError::InvalidCookie("Путь должен начинаться с /".into()));
        }
        (None, Some(domain.to_owned()), Some(path.to_owned()))
    };
    let secure = input["secure"].as_bool().unwrap_or(false);
    let http_only = input["httpOnly"].as_bool().unwrap_or(false);
    let expires = input["expires"]
        .as_f64()
        .or_else(|| input["expirationDate"].as_f64())
        .filter(|v| v.is_finite() && *v > 0.0);
    let same_site = match input["sameSite"].as_str() {
        Some(s) => match s.to_ascii_lowercase().as_str() {
            "strict" => Some("Strict".to_owned()),
            "lax" => Some("Lax".to_owned()),
            "none" | "no_restriction" => Some("None".to_owned()),
            "unspecified" | "" => None,
            _ => return Err(CoreError::InvalidCookie("Некорректный SameSite".into())),
        },
        None => None,
    };
    Ok(CookieRecord {
        name: name.to_owned(),
        value: value.to_owned(),
        url,
        domain,
        path,
        secure,
        http_only,
        expires,
        same_site,
    })
}

pub fn cookie_to_cdp(cookie: &CookieRecord) -> Value {
    let mut obj = json!({
        "name": cookie.name,
        "value": cookie.value,
        "secure": cookie.secure,
        "httpOnly": cookie.http_only,
    });
    if let Some(url) = &cookie.url {
        obj["url"] = json!(url);
    } else {
        if let Some(domain) = &cookie.domain {
            obj["domain"] = json!(domain);
        }
        obj["path"] = json!(cookie.path.as_deref().unwrap_or("/"));
    }
    if let Some(expires) = cookie.expires.filter(|v| v.is_finite() && *v > 0.0) {
        obj["expires"] = json!(expires);
    }
    if let Some(same_site) = &cookie.same_site {
        obj["sameSite"] = json!(same_site);
    }
    obj
}

pub fn format_cookies(cookies: &[CookieRecord], format: CookieFormat) -> Result<String, CoreError> {
    match format {
        CookieFormat::Json => Ok(serde_json::to_string_pretty(cookies)?),
        CookieFormat::Netscape => {
            let mut out = String::from("# Netscape HTTP Cookie File\n");
            for c in cookies {
                let domain = c
                    .domain
                    .as_deref()
                    .or_else(|| {
                        c.url
                            .as_deref()
                            .and_then(|u| url::Url::parse(u).ok())
                            .and_then(|u| u.host_str().map(|s| s.to_owned()))
                            .as_deref()
                            .map(|_| "")
                    })
                    .unwrap_or("");
                let owned_domain = if domain.is_empty() {
                    c.url
                        .as_deref()
                        .and_then(|u| url::Url::parse(u).ok())
                        .and_then(|u| u.host_str().map(str::to_owned))
                        .unwrap_or_default()
                } else {
                    domain.to_owned()
                };
                if owned_domain.is_empty() {
                    continue;
                }
                let prefix = if c.http_only { "#HttpOnly_" } else { "" };
                let include_subdomains = if owned_domain.starts_with('.') {
                    "TRUE"
                } else {
                    "FALSE"
                };
                let path = c.path.as_deref().unwrap_or("/");
                let secure = if c.secure { "TRUE" } else { "FALSE" };
                let expires = c.expires.map(|v| v.max(0.0) as u64).unwrap_or(0);
                out.push_str(&format!(
                    "{prefix}{owned_domain}\t{include_subdomains}\t{path}\t{secure}\t{expires}\t{}\t{}\n",
                    c.name, c.value
                ));
            }
            Ok(out)
        }
    }
}
