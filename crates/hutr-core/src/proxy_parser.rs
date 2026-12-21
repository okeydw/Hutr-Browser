use crate::{
    error::CoreError,
    model::{Proxy, Scheme},
};
use serde::{Deserialize, Serialize};
use url::Url;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedProxy {
    pub scheme: Scheme,
    pub host: String,
    pub port: u16,
    pub username: Option<String>,
    pub password: Option<String>,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ParsedLine {
    Proxy(ParsedProxy),
    TunnelUri(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BulkParseError {
    pub line: usize,
    pub message: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BulkParseResult {
    pub proxies: Vec<(usize, ParsedProxy)>,
    pub tunnels: Vec<(usize, String)>,
    pub errors: Vec<BulkParseError>,
}

pub fn strip_ipv6_brackets(host: &str) -> &str {
    host.strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(host)
}

pub fn is_tunnel_uri(raw: &str) -> bool {
    let lower = raw.trim().to_ascii_lowercase();
    lower.starts_with("vless://")
        || lower.starts_with("hy2://")
        || lower.starts_with("hysteria2://")
}

fn decode_userinfo(input: &str) -> Result<String, CoreError> {
    let mut bytes = Vec::new();
    let mut rest = input.as_bytes();
    while let Some((&first, tail)) = rest.split_first() {
        if first == b'%' {
            if tail.len() < 2 {
                return Err(CoreError::InvalidProxy("Некорректное экранирование".into()));
            }
            let hex = std::str::from_utf8(&tail[..2])
                .map_err(|_| CoreError::InvalidProxy("Некорректное экранирование".into()))?;
            let val = u8::from_str_radix(hex, 16)
                .map_err(|_| CoreError::InvalidProxy("Некорректное экранирование".into()))?;
            bytes.push(val);
            rest = &tail[2..];
        } else {
            bytes.push(first);
            rest = tail;
        }
    }
    String::from_utf8(bytes)
        .map_err(|_| CoreError::InvalidProxy("Учётные данные должны быть в UTF-8".into()))
}

fn parse_host_port(raw: &str) -> Result<(String, u16), CoreError> {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix('[') {
        let (host, after) = rest
            .split_once(']')
            .ok_or_else(|| CoreError::InvalidProxy("Незакрытая скобка IPv6".into()))?;
        let port_str = after
            .strip_prefix(':')
            .ok_or_else(|| CoreError::InvalidProxy("Укажите порт прокси".into()))?;
        let port = parse_port(port_str)?;
        if host.parse::<std::net::Ipv6Addr>().is_err() {
            return Err(CoreError::InvalidProxy("Некорректный IPv6 адрес".into()));
        }
        return Ok((host.to_owned(), port));
    }
    let (host, port_str) = trimmed
        .rsplit_once(':')
        .ok_or_else(|| CoreError::InvalidProxy("Укажите адрес в формате host:port".into()))?;
    let host = host.trim();
    if host.is_empty() || host.contains(char::is_whitespace) || host.contains('/') {
        return Err(CoreError::InvalidProxy("Некорректный адрес прокси".into()));
    }
    Ok((host.to_owned(), parse_port(port_str)?))
}

fn parse_port(raw: &str) -> Result<u16, CoreError> {
    let port: u16 = raw
        .trim()
        .parse()
        .map_err(|_| CoreError::InvalidProxy("Некорректный порт прокси".into()))?;
    if port == 0 {
        return Err(CoreError::InvalidProxy("Недопустимый порт прокси".into()));
    }
    Ok(port)
}

fn validate_credentials(
    username: &Option<String>,
    password: &Option<String>,
) -> Result<(), CoreError> {
    if username.is_some() != password.is_some() {
        return Err(CoreError::InvalidProxy("Укажите логин и пароль вместе".into()));
    }
    if let (Some(user), Some(pass)) = (username, password) {
        if user.is_empty() || pass.is_empty() || user.len() > 255 || pass.len() > 255 || user.contains(':') {
            return Err(CoreError::InvalidProxy("Некорректные учётные данные прокси".into()));
        }
    }
    Ok(())
}

fn parse_scheme_str(raw: &str) -> Result<Scheme, CoreError> {
    match raw.to_ascii_lowercase().as_str() {
        "http" => Ok(Scheme::Http),
        "https" => Ok(Scheme::Https),
        "socks5" | "socks5h" => Ok(Scheme::Socks5),
        _ => Err(CoreError::InvalidProxy("Поддерживаются HTTP, HTTPS и SOCKS5".into())),
    }
}

fn parse_colon_quad(body: &str, scheme: Scheme) -> Result<ParsedProxy, CoreError> {
    let (host, port, user, pass) = if let Some(rest) = body.strip_prefix('[') {
        let (addr, after) = rest
            .split_once(']')
            .ok_or_else(|| CoreError::InvalidProxy("Незакрытая скобка IPv6".into()))?;
        if addr.parse::<std::net::Ipv6Addr>().is_err() {
            return Err(CoreError::InvalidProxy("Некорректный IPv6 адрес".into()));
        }
        let after = after
            .strip_prefix(':')
            .ok_or_else(|| CoreError::InvalidProxy("Укажите порт прокси".into()))?;
        let parts: Vec<&str> = after.splitn(3, ':').collect();
        match parts.as_slice() {
            [p] => (addr.to_owned(), parse_port(p)?, None, None),
            [p, u, pw] => (addr.to_owned(), parse_port(p)?, Some((*u).to_owned()), Some((*pw).to_owned())),
            _ => return Err(CoreError::InvalidProxy("Ожидается [ipv6]:port или [ipv6]:port:user:pass".into())),
        }
    } else {
        let parts: Vec<&str> = body.splitn(4, ':').collect();
        match parts.as_slice() {
            [h, p] => {
                let (host, port) = parse_host_port(&format!("{h}:{p}"))?;
                (host, port, None, None)
            }
            [h, p, u, pw] => {
                let (host, port) = parse_host_port(&format!("{h}:{p}"))?;
                (host, port, Some((*u).to_owned()), Some((*pw).to_owned()))
            }
            _ => return Err(CoreError::InvalidProxy("Ожидается host:port или host:port:user:pass".into())),
        }
    };
    validate_credentials(&user, &pass)?;
    let label = format!("{host}:{port}");
    Ok(ParsedProxy {
        scheme,
        host,
        port,
        username: user,
        password: pass,
        label,
    })
}

pub fn parse_proxy_str(raw: &str, default_scheme: Scheme) -> Result<ParsedProxy, CoreError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(CoreError::InvalidProxy("Пустая строка прокси".into()));
    }
    if let Some((scheme_str, rest)) = trimmed.split_once("://") {
        let scheme = parse_scheme_str(scheme_str)?;
        let rest_no_slash = rest.trim_end_matches('/');
        if !rest_no_slash.contains('@')
            && !rest_no_slash.contains('/')
            && !rest_no_slash.contains('?')
            && !rest_no_slash.contains('#')
        {
            let colon_count = if let Some(after_bracket) = rest_no_slash.split_once(']').map(|(_, a)| a) {
                after_bracket.matches(':').count()
            } else {
                rest_no_slash.matches(':').count()
            };
            if colon_count >= 3 {
                return parse_colon_quad(rest_no_slash, scheme);
            }
        }
        let url = Url::parse(trimmed)
            .map_err(|e| CoreError::InvalidProxy(format!("Некорректный URL прокси: {e}")))?;
        if !matches!(url.path(), "" | "/") || url.query().is_some() || url.fragment().is_some() {
            return Err(CoreError::InvalidProxy(
                "URL прокси должен содержать только адрес и учётные данные".into(),
            ));
        }
        let host = match url.host() {
            Some(url::Host::Domain(value)) => value.to_owned(),
            Some(url::Host::Ipv4(value)) => value.to_string(),
            Some(url::Host::Ipv6(value)) => value.to_string(),
            None => return Err(CoreError::InvalidProxy("Отсутствует адрес прокси".into())),
        };
        let port = url
            .port_or_known_default()
            .ok_or_else(|| CoreError::InvalidProxy("Укажите порт прокси".into()))?;
        if port == 0 {
            return Err(CoreError::InvalidProxy("Недопустимый порт прокси".into()));
        }
        let username = if !url.username().is_empty() {
            Some(decode_userinfo(url.username())?)
        } else {
            None
        };
        let password = match url.password() {
            Some(p) => Some(decode_userinfo(p)?),
            None => None,
        };
        validate_credentials(&username, &password)?;
        let label = format!("{host}:{port}");
        return Ok(ParsedProxy {
            scheme,
            host,
            port,
            username,
            password,
            label,
        });
    }

    if let Some((auth, host_port)) = trimmed.rsplit_once('@') {
        let (user, pass) = auth
            .split_once(':')
            .ok_or_else(|| CoreError::InvalidProxy("Укажите логин и пароль через двоеточие".into()))?;
        let username = Some(decode_userinfo(user)?);
        let password = Some(decode_userinfo(pass)?);
        validate_credentials(&username, &password)?;
        let (host, port) = parse_host_port(host_port)?;
        let label = format!("{host}:{port}");
        return Ok(ParsedProxy {
            scheme: default_scheme,
            host,
            port,
            username,
            password,
            label,
        });
    }

    parse_colon_quad(trimmed, default_scheme)
}

pub fn parse_proxy_into_model(
    value: &str,
    label: Option<String>,
    default_scheme: Scheme,
) -> Result<(Proxy, Option<String>), CoreError> {
    let parsed = parse_proxy_str(value, default_scheme)?;
    let final_label = label
        .filter(|v| !v.trim().is_empty())
        .unwrap_or(parsed.label);
    Ok((
        Proxy {
            label: final_label,
            scheme: parsed.scheme,
            host: parsed.host,
            port: parsed.port,
            username: parsed.username,
            credential: None,
            persisted: None,
            enabled: true,
        },
        parsed.password,
    ))
}

pub fn parse_proxy_list(input: &str, default_scheme: Scheme) -> BulkParseResult {
    let mut out = BulkParseResult::default();
    for (index, raw_line) in input.lines().enumerate() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let line = index + 1;
        if is_tunnel_uri(trimmed) {
            out.tunnels.push((line, trimmed.to_owned()));
            continue;
        }
        match parse_proxy_str(trimmed, default_scheme) {
            Ok(proxy) => out.proxies.push((line, proxy)),
            Err(err) => out.errors.push(BulkParseError {
                line,
                message: err.to_string(),
            }),
        }
    }
    out
}
