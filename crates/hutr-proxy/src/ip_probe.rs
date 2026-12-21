use crate::Route;
use hutr_core::{catalogs::country_geo_preset, model::Scheme};
use hutr_sdk::ProxyProbeReport;
use std::time::{Duration, Instant};

fn build_client(route: Option<&Route>) -> Option<reqwest::Client> {
    let mut builder = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(6));
    if let Some(route) = route {
        let host = if route.proxy.host.contains(':') {
            format!("[{}]", route.proxy.host)
        } else {
            route.proxy.host.clone()
        };
        let scheme = match route.proxy.scheme {
            Scheme::Http => "http",
            Scheme::Https => "https",
            Scheme::Socks5 => "socks5h",
        };
        let mut address = url::Url::parse(&format!("{scheme}://{host}:{}", route.proxy.port)).ok()?;
        if let (Some(username), Some(password)) = (&route.proxy.username, &route.password) {
            address.set_username(username).ok()?;
            address.set_password(Some(password)).ok()?;
        }
        builder = builder.proxy(reqwest::Proxy::all(address.as_str()).ok()?);
    }
    builder.build().ok()
}

pub async fn probe_exit_ip(route: Option<&Route>) -> ProxyProbeReport {
    let Some(client) = build_client(route) else {
        return ProxyProbeReport::default();
    };
    let start = Instant::now();
    if let Ok(resp) = client
        .get("https://www.cloudflare.com/cdn-cgi/trace")
        .send()
        .await
    {
        if resp.status().is_success() {
            let latency_ms = start.elapsed().as_millis() as u64;
            if let Ok(text) = resp.text().await {
                let mut ip = None;
                let mut country = None;
                for line in text.lines() {
                    if let Some(val) = line.strip_prefix("ip=") {
                        ip = Some(val.trim().to_owned());
                    } else if let Some(val) = line.strip_prefix("loc=") {
                        let code = val.trim().to_ascii_uppercase();
                        if code.len() == 2 && code != "XX" && code != "T1" {
                            country = Some(code);
                        }
                    }
                }
                let geo = country.as_deref().and_then(country_geo_preset);
                if ip.is_some() {
                    return ProxyProbeReport {
                        ip,
                        country,
                        latency_ms: Some(latency_ms),
                        suggested_timezone: geo.map(|g| g.timezone.to_owned()),
                        suggested_locale: geo.map(|g| g.locale.to_owned()),
                    };
                }
            }
        }
    }
    let start = Instant::now();
    if let Ok(resp) = client.get("https://api.ipify.org").send().await {
        if resp.status().is_success() {
            let latency_ms = start.elapsed().as_millis() as u64;
            if let Ok(body) = resp.text().await {
                let trimmed = body.trim();
                if trimmed.parse::<std::net::IpAddr>().is_ok() {
                    return ProxyProbeReport {
                        ip: Some(trimmed.to_owned()),
                        country: None,
                        latency_ms: Some(latency_ms),
                        suggested_timezone: None,
                        suggested_locale: None,
                    };
                }
            }
        }
    }
    ProxyProbeReport::default()
}
