use super::*;
use hutr_core::model::Scheme;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProxyInput {
    label: String,
    scheme: Scheme,
    host: String,
    port: u16,
    username: Option<String>,
    password: Option<String>,
    #[serde(default)]
    persist: bool,
}

impl ProxyInput {
    fn validate(&mut self) -> Result<()> {
        self.label = self.label.trim().to_owned();
        ensure!(
            !self.label.is_empty()
                && self.label.len() <= 200
                && !self.label.chars().any(char::is_control),
            "Укажите название прокси до 200 байт"
        );
        ensure!(self.port > 0, "Порт должен быть от 1 до 65535");
        let host = self.host.trim();
        ensure!(
            !host.is_empty()
                && !host.chars().any(|c| c.is_control()
                    || c.is_whitespace()
                    || matches!(c, '/' | '\\' | '?' | '#' | '@' | '%')),
            "Введите адрес без протокола, логина и пути"
        );
        self.host = match host.parse::<std::net::IpAddr>() {
            Ok(ip) => ip.to_string(),
            Err(_) => match url::Host::parse(host).context("Некорректный адрес прокси")?
            {
                url::Host::Domain(domain) => {
                    ensure!(
                        domain.len() <= 253
                            && domain.split('.').all(|part| !part.is_empty()
                                && part.len() <= 63
                                && !part.starts_with('-')
                                && !part.ends_with('-')
                                && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')),
                        "Некорректное имя сервера"
                    );
                    domain
                }
                url::Host::Ipv4(ip) => ip.to_string(),
                url::Host::Ipv6(ip) => ip.to_string(),
            },
        };
        if let Some(login) = &self.username {
            ensure!(
                !login.trim().is_empty()
                    && login.len() <= 255
                    && !login.contains(':')
                    && !login.chars().any(char::is_control),
                "Проверьте логин прокси"
            );
        }
        if let Some(password) = &self.password {
            ensure!(
                self.username.is_some()
                    && !password.is_empty()
                    && password.len() <= 255
                    && !password.chars().any(char::is_control),
                "Укажите логин и пароль прокси"
            );
        }
        Ok(())
    }
}

impl Manager {
    pub(super) fn save_proxy(&self, id: Option<Uuid>, value: Value) -> Result<Uuid> {
        let specifies_login = value.get("username").is_some();
        let mut input: ProxyInput = serde_json::from_value(value)
            .map_err(|_| anyhow::anyhow!("Проверьте поля прокси и порт от 1 до 65535"))?;
        input.validate()?;
        let editing = id.is_some();
        let id = id.unwrap_or_else(Uuid::new_v4);
        let fresh = if let Some(password) = input.password.take() {
            let key = Uuid::new_v4();
            self.secrets.set(key, password, input.persist)?;
            Some(key)
        } else {
            None
        };
        let guard = self.checking.lock().unwrap();
        let saved = self.store.update(|config| {
            let old = config.proxies.get(&id);
            ensure!(!editing || old.is_some(), "Прокси уже удалён");
            ensure!(
                specifies_login || old.is_none_or(|v| v.username.is_none()),
                "Укажите логин или явно отключите авторизацию"
            );
            let mut item = Proxy {
                label: input.label,
                scheme: input.scheme,
                host: input.host,
                port: input.port,
                username: input.username,
                credential: fresh,
                persisted: fresh.map(|_| input.persist),
                enabled: old.is_none_or(|v| v.enabled),
            };
            if item.username.is_some() && fresh.is_none() {
                let old = old.context("Введите пароль прокси")?;
                ensure!(
                    old.host == item.host
                        && old.port == item.port
                        && old.scheme == item.scheme
                        && old.username == item.username,
                    "После изменения сервера, протокола или логина введите новый пароль"
                );
                item.credential = old.credential;
                item.persisted = old.persisted;
            }
            let changed = old.is_none_or(|old| {
                old.host != item.host
                    || old.port != item.port
                    || old.scheme != item.scheme
                    || old.credential != item.credential
                    || old.username != item.username
            });
            Ok((config.proxies.insert(id, item), changed))
        });
        if matches!(&saved, Ok((_, true))) {
            self.health.lock().unwrap().remove(&id);
        }
        drop(guard);
        match saved {
            Ok((previous, changed)) => {
                if let Some(old) = previous.filter(|p| changed && p.username.is_some()) {
                    self.forget_proxy_password(id, &old)?;
                }
                Ok(id)
            }
            Err(error) => {
                if let Some(key) = fresh {
                    self.secrets.forget(key, input.persist)?;
                }
                Err(error)
            }
        }
    }

    fn forget_proxy_password(&self, id: Uuid, item: &Proxy) -> Result<()> {
        if item.username.is_some() {
            self.secrets.forget(item.credential.unwrap_or(id),item.persisted.unwrap_or(true))
                .context("Запись обновлена, но удалить прежний пароль из системного хранилища не удалось")?;
        }
        Ok(())
    }

    pub(super) fn remove_proxy(&self, id: Uuid) -> Result<()> {
        let item = self.store.update(|config| {
            ensure!(
                !config::binding_in_use(config, &Binding::Single(id))
                    && !config.groups.values().any(|v| v.proxy_ids.contains(&id)),
                "Прокси используется профилем, пресетом или группой"
            );
            config.proxies.remove(&id).context("Прокси не найден")
        })?;
        self.health.lock().unwrap().remove(&id);
        self.refresh();
        self.forget_proxy_password(id, &item)
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/connection_edit.rs"]
mod tests;
