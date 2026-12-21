use super::*;

pub(super) fn rejected_lines(text:&str)->Vec<usize>{
    let mut seen=std::collections::BTreeSet::new();
    text.lines().enumerate().filter_map(|(i,raw)|{
        let line=raw.trim();
        if line.is_empty(){return None;}
        (!seen.insert(line)||detect(line,false).is_err()).then_some(i+1)
    }).collect()
}

pub(super) fn detect(text: &str, persist: bool) -> Result<(Rpc, String)> {
    use hutr_core::model::{Proxy, Scheme};
    use std::collections::BTreeMap;
    let mut counts = BTreeMap::<&str, usize>::new();
    let mut proxies = Vec::new();
    let mut tunnels = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let row = proxies.len() + tunnels.len() + 1;
        ensure!(
            row <= 250 && line.len() <= 8192,
            "До 250 записей, до 8 КиБ на строку"
        );
        let scheme = line.split_once("://").map(|(s, _)| s.to_ascii_lowercase());
        let label = match scheme.as_deref() {
            Some("vless" | "hysteria2" | "hy2") => {
                ensure!(tunnels.len() < 100, "До 100 ссылок VPN за один раз");
                let value = parse_link(line, persist)
                    .map_err(|_| anyhow::anyhow!("Проверьте параметры VPN в строке {}", i + 1))?;
                ensure!(
                    !tunnels.iter().any(|(_, v)| v == &value),
                    "Повтор ссылки в строке {}",
                    i + 1
                );
                tunnels.push((row, value));
                if scheme.as_deref() == Some("vless") {
                    "VLESS"
                } else {
                    "Hysteria 2"
                }
            }
            _ => {
                let url = if scheme.is_some() {
                    line.to_owned()
                } else {
                    let (_, port) = line.rsplit_once(':').with_context(|| {
                        format!("Укажите адрес и порт прокси в строке {}", i + 1)
                    })?;
                    ensure!(
                        port.parse::<u16>().is_ok(),
                        "Проверьте порт в строке {}",
                        i + 1
                    );
                    format!("http://{line}")
                };
                let (proxy, _) = Proxy::parse(&url, None).map_err(|_| {
                    anyhow::anyhow!(
                        "Проверьте строку {}. Ссылку подписки вставляйте отдельно.",
                        i + 1
                    )
                })?;
                ensure!(
                    !proxies.iter().any(|(_, s)| s == &url),
                    "Повтор прокси в строке {}",
                    i + 1
                );
                proxies.push((row, url));
                match proxy.scheme {
                    Scheme::Http => "HTTP",
                    Scheme::Https => "HTTPS",
                    Scheme::Socks5 => "SOCKS5",
                }
            }
        };
        *counts.entry(label).or_default() += 1;
    }
    ensure!(!counts.is_empty(), "Добавьте адрес или ссылку");
    let task = if tunnels.is_empty() {
        Rpc::ImportProxies {
            lines: proxies.into_iter().map(|(_, s)| s).collect(),
            persist,
        }
    } else if proxies.is_empty() {
        Rpc::ImportTunnels {
            values: tunnels.into_iter().map(|(_, v)| v).collect(),
        }
    } else {
        Rpc::ImportConnections {
            proxies,
            tunnels,
            persist,
        }
    };
    Ok((
        task,
        counts
            .into_iter()
            .map(|(name, n)| format!("{name} · {n}"))
            .collect::<Vec<_>>()
            .join("     "),
    ))
}

pub(super) struct Draft {
    pub import: bool,
    pub persist: Option<bool>,
    pub missing: bool,
    auth: bool,
    had_auth: bool,
    port: String,
    secret: String,
    visible: bool,
    parse_error: Option<String>,
}

pub(super) fn parse_link(raw: &str, persist: bool) -> Result<Value> {
    use hutr_proxy::tunnel::{Endpoint, Protocol, Transport};
    use percent_encoding::percent_decode_str;
    let raw = raw.trim();
    ensure!(
        raw.len() <= 8192 && !raw.chars().any(|c| c.is_control() || c.is_whitespace()),
        "Проверьте длину и пробелы в ссылке VPN"
    );
    let link = url::Url::parse(raw).map_err(|_| anyhow::anyhow!("Проверьте ссылку VPN"))?;
    let protocol = match link.scheme() {
        "vless" => Protocol::Vless,
        "hy2" | "hysteria2" => Protocol::Hysteria2,
        _ => anyhow::bail!("Поддерживаются ссылки VLESS и Hysteria 2"),
    };
    ensure!(
        link.password().is_none() && matches!(link.path(), "" | "/"),
        "Проверьте формат ссылки VPN"
    );
    let host = link
        .host_str()
        .context("Укажите сервер")?
        .trim_matches(['[', ']'])
        .to_owned();
    let params: std::collections::BTreeMap<_, _> = link.query_pairs().collect();
    ensure!(
        params.len() == link.query_pairs().count(),
        "В ссылке повторяются параметры"
    );
    let get = |key: &str| params.get(key).map(|s| s.as_ref());
    let transport = if protocol == Protocol::Vless
        && get("type") == Some("xhttp")
        && get("security") == Some("reality")
    {
        Transport::XhttpReality
    } else {
        ensure!(
            params.iter().all(|(k, v)| match (k.as_ref(), v.as_ref()) {
                ("sni", _) | ("security", "tls") => true,
                ("encryption", "none") | ("type", "tcp") => protocol == Protocol::Vless,
                ("insecure", "0" | "false") => protocol == Protocol::Hysteria2,
                _ => false,
            }),
            "Ссылка содержит неподдерживаемые параметры транспорта или TLS"
        );
        Transport::Standard
    };
    let name = link
        .fragment()
        .and_then(|s| percent_decode_str(s).decode_utf8().ok())
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| host.clone());
    ensure!(
        !name.chars().any(char::is_control),
        "Недопустимое имя подключения"
    );
    let endpoint = Endpoint {
        name,
        protocol,
        transport,
        host,
        port: link.port().unwrap_or(443),
        server_name: get("sni").map(str::to_owned),
    };
    let secret = if transport == Transport::XhttpReality {
        raw.to_owned()
    } else {
        percent_decode_str(link.username())
            .decode_utf8()
            .context("Ошибка кодировки ключа")?
            .into_owned()
    };
    endpoint.validate()?;
    endpoint.validate_secret(&secret)?;
    let mut value = serde_json::to_value(endpoint)?;
    value["secret"] = json!(secret);
    value["persist"] = json!(persist);
    Ok(value)
}

impl Draft {
    pub fn remember(&self, vpn: bool) -> bool {
        self.persist.unwrap_or(vpn && cfg!(any(windows, target_os = "linux")))
    }

    pub fn vpn_import(text: &str) -> bool {
        if subscription::is_link(text) {
            return true;
        }
        !text.trim().is_empty() && text.lines().map(str::trim).filter(|s| !s.is_empty()).all(|s| {
            s.split_once("://").is_some_and(|(scheme, _)| {
                matches!(scheme.to_ascii_lowercase().as_str(), "vless" | "hysteria2" | "hy2")
            })
        })
    }

    fn fill(&mut self, data: &mut Value) -> Result<()> {
        let mut item = parse_link(&self.secret, self.remember(true))?;
        let map = item.as_object_mut().unwrap();
        self.secret = map.remove("secret").unwrap().as_str().unwrap().to_owned();
        map.remove("persist");
        self.port = item["port"].to_string();
        *data = item;
        Ok(())
    }

    pub fn from_data(data: &Value) -> Self {
        let auth = data["username"].is_string();
        Self {
            import: false,
            persist: None,
            missing: false,
            auth,
            had_auth: auth,
            port: data["port"]
                .as_u64()
                .map(|v| v.to_string())
                .unwrap_or_default(),
            secret: String::new(),
            visible: false,
            parse_error: None,
        }
    }

    pub fn revision(&self) -> u64 {
        super::super::revision(&(self.persist, self.auth, &self.port, !self.secret.is_empty()))
    }

    pub fn storage(&mut self, ui: &mut Ui, enabled: bool, vpn: bool) {
        let mut persist = self.remember(vpn);
        ui.add_enabled_ui(enabled, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label("Хранение");
                let saved = controls::segment(ui, &mut persist, true, "В системе");
                let temporary = controls::segment(ui, &mut persist, false, "До выхода");
                if saved.clicked() || temporary.clicked() {
                    self.persist = Some(persist);
                }
            });
        });
        ui.small(if !enabled {
            "Чтобы изменить хранение, введите новый ключ или пароль."
        } else if persist {
            "Ключи и пароли сохранятся в системном хранилище текущего пользователя."
        } else {
            "После выхода из Hutr ключи и пароли потребуется ввести заново."
        });
    }

    fn password(&mut self, ui: &mut Ui, p: Palette, label: &str, replace: bool, vpn: bool) -> bool {
        let mut changed = false;
        if self.missing && self.secret.is_empty() {
            ui.colored_label(
                p.red,
                "Временные данные удалены при выходе. Введите их заново.",
            );
        }
        let replace = replace && !self.missing;
        controls::caption(ui, label);
        ui.horizontal(|ui| {
            let hint = if replace {
                "Оставьте пустым, чтобы сохранить прежнее значение"
            } else {
                "Обязательное поле"
            };
            let width = (ui.available_width() - 134.).max(130.);
            let response = ui.add(controls::Field::new(
                TextEdit::singleline(&mut self.secret)
                    .password(!self.visible)
                    .desired_width(width)
                    .hint_text(theme::hint(p, hint)),
            ));
            if response.changed() {
                changed = true;
                self.parse_error = None;
            }
            if ui
                .neon_button(if self.visible {
                    "Скрыть"
                } else {
                    "Показать"
                })
                .clicked()
            {
                self.visible = !self.visible;
            }
        });
        self.storage(ui, !replace || !self.secret.is_empty(), vpn);
        changed
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        p: Palette,
        kind: Kind,
        id: Option<Uuid>,
        data: &mut Value,
    ) {
        let proxy = kind == Kind::Proxy;
        let editing = id.is_some();
        let label = if proxy { "label" } else { "name" };
        let details_width = ui.available_width() - 192.;
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                vec2(details_width, 0.),
                Layout::top_down(Align::Min),
                |ui| {
                    entry(ui, "Название", &mut data[label]);
                },
            );
            ui.vertical(|ui| {
                if proxy {
                    choice(
                        ui,
                        "Протокол",
                        &mut data["scheme"],
                        &[("http", "HTTP"), ("https", "HTTPS"), ("socks5", "SOCKS5")],
                    );
                } else {
                    choice(
                        ui,
                        "Протокол",
                        &mut data["protocol"],
                        &[("vless", "VLESS"), ("hysteria2", "Hysteria 2")],
                    );
                    if data["protocol"] != "vless" {
                        data["transport"] = json!("standard");
                    }
                }
            });
        });
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                vec2(details_width, 0.),
                Layout::top_down(Align::Min),
                |ui| {
                    entry(ui, "Сервер", &mut data["host"]);
                },
            );
            ui.vertical(|ui| {
                controls::caption(ui, "Порт");
                ui.add(controls::Field::new(
                    TextEdit::singleline(&mut self.port).desired_width(f32::INFINITY),
                ));
            });
        });
        if proxy {
            controls::check(ui, &mut self.auth, "Использовать логин и пароль");
            if self.auth {
                entry(ui, "Логин", &mut data["username"]);
                self.password(
                    ui,
                    p,
                    if self.had_auth {
                        "Новый пароль"
                    } else {
                        "Пароль"
                    },
                    self.had_auth,
                    false,
                );
            } else if self.had_auth {
                ui.colored_label(
                    p.red,
                    "При сохранении авторизация будет отключена, прежний пароль удалён.",
                );
            }
        } else {
            ui.columns(2, |cols| {
                cols[0].add_enabled_ui(data["protocol"] == "vless", |ui| {
                    choice(
                        ui,
                        "Транспорт",
                        &mut data["transport"],
                        &[
                            ("standard", "Стандартный"),
                            ("xhttpReality", "XHTTP / REALITY"),
                        ],
                    );
                });
                entry(
                    &mut cols[1],
                    "Имя сервера TLS (SNI)",
                    &mut data["serverName"],
                );
            });
            let expected = if data["protocol"] == "hysteria2" {
                "Пароль Hysteria 2"
            } else if data["transport"] == "xhttpReality" {
                "Ссылка VLESS"
            } else {
                "UUID VLESS"
            };
            let changed =
                self.password(ui, p, &format!("Ключ VPN · {expected} или ссылка"), editing, true);
            if changed
                && ["vless://", "hy2://", "hysteria2://"]
                    .iter()
                    .any(|s| self.secret.trim().starts_with(s))
            {
                self.parse_error = self.fill(data).err().map(|e| e.to_string());
            }
            if let Some(message) = &self.parse_error {
                ui.colored_label(p.red, message);
            }
            ui.colored_label(
                p.muted,
                "Вставьте ссылку VLESS или Hysteria 2 в поле ключа для заполнения параметров.",
            );
        }
        if editing {
            ui.colored_label(p.muted,"Привязки сохранятся. Для применения изменений в открытых окнах перезапустите соответствующие профили.");
        }
    }

    pub fn save(&self, kind: Kind, id: Option<Uuid>, data: &Value) -> Result<Rpc> {
        if let Some(error) = &self.parse_error {
            anyhow::bail!("{error}");
        }
        let port = self
            .port
            .trim()
            .parse::<u16>()
            .ok()
            .filter(|v| *v > 0)
            .context("Порт должен быть от 1 до 65535")?;
        let host = data["host"].as_str().unwrap_or("").trim();
        ensure!(!host.is_empty(), "Введите имя или IP-адрес сервера");
        let label = name(data).trim();
        ensure!(!label.is_empty(), "Укажите название");
        let mut value = if kind == Kind::Proxy {
            let login = if self.auth {
                Some(
                    data["username"]
                        .as_str()
                        .filter(|v| !v.trim().is_empty())
                        .context("Введите логин или отключите авторизацию")?,
                )
            } else {
                None
            };
            let mut item = json!({"label":label,"host":host,"port":port,"scheme":data["scheme"],"username":login});
            if self.auth && !self.secret.is_empty() {
                item["password"] = json!(self.secret);
            } else if self.auth && (!self.had_auth || self.missing) {
                anyhow::bail!("Введите пароль");
            }
            item
        } else {
            let sni = data["serverName"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let mut item = json!({"name":label,"host":host,"port":port,"protocol":data["protocol"],"transport":data["transport"],"serverName":sni});
            if !self.secret.is_empty() {
                item["secret"] = json!(self.secret);
            } else {
                ensure!(id.is_some() && !self.missing, "Введите ключ VPN");
            }
            item
        };
        if value["password"].is_string() || value["secret"].is_string() {
            value["persist"] = json!(self.remember(kind == Kind::Tunnel));
        }
        Ok(Rpc::Save {
            entity: kind.fields().1.into(),
            id,
            value,
        })
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/connection_form.rs"]
mod tests;
