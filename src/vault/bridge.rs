use super::*;
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State},
    http::{HeaderMap, StatusCode},
    routing::post,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Action {
    Fill,
    Save,
    Update,
}

#[derive(Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Fields {
    Login,
    Username,
    Password,
    None,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    id: Uuid,
    origin: String,
    action: Action,
    fields: Fields,
}

fn matches_site(url: &str, origin: &str) -> bool {
    url::Url::parse(url).is_ok_and(|site| {
        site.scheme() == "https"
            && site.username().is_empty()
            && site.password().is_none()
            && site.origin().ascii_serialization() == origin
    })
}

fn eligible(url: &str, scope: &str, origin: &str, profile: Uuid) -> bool {
    matches_site(url, origin) && (scope.is_empty() || Uuid::parse_str(scope) == Ok(profile))
}

struct Channel {
    profile: Uuid,
    host: String,
    auth: String,
    key: LessSafeKey,
    pending: Mutex<Option<Pending>>,
    hub: Hub,
}

struct Pending {
    id: Uuid,
    expires: Instant,
    reply: Option<Value>,
}

pub(crate) struct Prompt {
    channel: Weak<Channel>,
    pub profile: Uuid,
    pub origin: String,
    pub action: Action,
    pub fields: Fields,
    id: Uuid,
}

impl Prompt {
    pub fn active(&self) -> bool {
        self.channel.upgrade().is_some_and(|channel| {
            channel
                .pending
                .lock()
                .unwrap()
                .as_ref()
                .is_some_and(|p| p.id == self.id && p.reply.is_none() && p.expires > Instant::now())
        })
    }

    pub fn matches(&self, url: &str, scope: &str) -> bool {
        eligible(url, scope, &self.origin, self.profile)
    }

    pub fn approve(&self, vault: &Vault, id: EntryId) -> Result<()> {
        ensure!(self.action == Action::Fill, "Заполнение не запрошено");
        let row = vault.db.entry(id).context("Запись не найдена")?;
        ensure!(
            self.matches(
                row.get_url().unwrap_or_default(),
                row.get(SCOPE).unwrap_or_default()
            ),
            "Другой сайт или профиль"
        );
        let user = row.get_username().unwrap_or_default();
        let password = row.get_password().unwrap_or_default();
        let payload = match self.fields {
            Fields::Username if !user.is_empty() => (user, ""),
            Fields::Password if !password.is_empty() => ("", password),
            Fields::Login if !user.is_empty() && !password.is_empty() => (user, password),
            _ => anyhow::bail!("В записи нет нужных данных"),
        };
        let channel = self.channel.upgrade().context("Сессия закрыта")?;
        let mut bytes = Zeroizing::new(serde_json::to_vec(&payload)?);
        let mut nonce = [0; 12];
        SystemRandom::new()
            .fill(&mut nonce)
            .map_err(|_| anyhow::anyhow!("Ошибка генератора"))?;
        channel
            .key
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(format!("{}|{}", self.id, self.origin).as_bytes()),
                &mut *bytes,
            )
            .map_err(|_| anyhow::anyhow!("Ошибка шифрования"))?;
        let mut slot = channel.pending.lock().unwrap();
        let pending = slot
            .as_mut()
            .filter(|p| p.id == self.id && p.reply.is_none() && p.expires > Instant::now())
            .context("Запрос завершён")?;
        pending.reply = Some(json!({"iv":STANDARD.encode(nonce),"data":STANDARD.encode(&*bytes)}));
        pending.expires = Instant::now() + Duration::from_secs(5);
        Ok(())
    }
}

impl Drop for Prompt {
    fn drop(&mut self) {
        if let Some(channel) = self.channel.upgrade() {
            let mut slot = channel.pending.lock().unwrap();
            if slot
                .as_ref()
                .is_some_and(|p| p.id == self.id && p.reply.is_none())
            {
                *slot = None;
            }
        }
    }
}

#[derive(Default, Clone)]
pub(crate) struct Hub {
    inbox: Arc<Mutex<Option<Prompt>>>,
    wake: Arc<Mutex<Option<eframe::egui::Context>>>,
}

impl Hub {
    pub fn listen(&self, ctx: &eframe::egui::Context) {
        *self.wake.lock().unwrap() = Some(ctx.clone());
    }

    pub fn take(&self) -> Option<Prompt> {
        self.inbox.lock().unwrap().take().filter(Prompt::active)
    }
}

impl Channel {
    fn authorized(&self, headers: &HeaderMap) -> bool {
        let origin = format!(
            "chrome-extension://{}",
            crate::chromium_prefs::SESSION_EXTENSION_ID
        );
        headers.get("origin").is_some_and(|v| v == origin.as_str())
            && headers.get("host").is_some_and(|v| v == self.host.as_str())
            && headers
                .get("authorization")
                .is_some_and(|v| v == self.auth.as_str())
    }

    fn begin(self: &Arc<Self>, request: Request) -> Result<(), StatusCode> {
        if request.id.is_nil()
            || !matches_site(&request.origin, &request.origin)
            || (request.fields == Fields::None && request.action == Action::Fill)
        {
            return Err(StatusCode::BAD_REQUEST);
        }
        let mut inbox = self.hub.inbox.lock().unwrap();
        if inbox.as_ref().is_some_and(Prompt::active) {
            return Err(StatusCode::CONFLICT);
        }
        *inbox = None;
        let mut slot = self.pending.lock().unwrap();
        if slot.as_ref().is_some_and(|p| p.expires > Instant::now()) {
            return Err(StatusCode::CONFLICT);
        }
        *slot = Some(Pending {
            id: request.id,
            expires: Instant::now() + Duration::from_secs(90),
            reply: None,
        });
        *inbox = Some(Prompt {
            channel: Arc::downgrade(self),
            profile: self.profile,
            origin: request.origin,
            action: request.action,
            fields: request.fields,
            id: request.id,
        });
        drop(slot);
        drop(inbox);
        if let Some(ctx) = self.hub.wake.lock().unwrap().as_ref() {
            ctx.request_repaint();
        }
        Ok(())
    }

    fn poll(&self, id: Uuid) -> Result<Value, StatusCode> {
        let mut slot = self.pending.lock().unwrap();
        let pending = slot
            .as_ref()
            .filter(|p| p.id == id && p.expires > Instant::now())
            .ok_or(StatusCode::GONE)?;
        if pending.reply.is_none() {
            return Ok(json!({"waiting":true}));
        }
        Ok(slot.take().unwrap().reply.unwrap())
    }
}

async fn begin(
    State(weak): State<Weak<Channel>>,
    headers: HeaderMap,
    Json(request): Json<Request>,
) -> StatusCode {
    let Some(channel) = weak.upgrade() else {
        return StatusCode::GONE;
    };
    if !channel.authorized(&headers) {
        return StatusCode::FORBIDDEN;
    }
    channel.begin(request).err().unwrap_or(StatusCode::ACCEPTED)
}

async fn poll(
    State(weak): State<Weak<Channel>>,
    headers: HeaderMap,
    Json(id): Json<Uuid>,
) -> Result<([(&'static str, &'static str); 1], Json<Value>), StatusCode> {
    let channel = weak.upgrade().ok_or(StatusCode::GONE)?;
    if !channel.authorized(&headers) {
        return Err(StatusCode::FORBIDDEN);
    }
    Ok(([("cache-control", "no-store")], Json(channel.poll(id)?)))
}

async fn cancel(
    State(weak): State<Weak<Channel>>,
    headers: HeaderMap,
    Json(id): Json<Uuid>,
) -> StatusCode {
    let Some(channel) = weak.upgrade() else {
        return StatusCode::GONE;
    };
    if !channel.authorized(&headers) {
        return StatusCode::FORBIDDEN;
    }
    let mut slot = channel.pending.lock().unwrap();
    if !slot.as_ref().is_some_and(|p| p.id == id) {
        return StatusCode::GONE;
    }
    *slot = None;
    drop(slot);
    if let Some(ctx) = channel.hub.wake.lock().unwrap().as_ref() {
        ctx.request_repaint();
    }
    StatusCode::NO_CONTENT
}

pub(crate) struct Bridge {
    pub(crate) port: u16,
    _channel: Arc<Channel>,
    task: tokio::task::JoinHandle<()>,
    _file: tempfile::TempPath,
}

impl Drop for Bridge {
    fn drop(&mut self) {
        self.task.abort();
    }
}

pub(crate) async fn start(
    directory: &Path,
    profile: Uuid,
    hub: Option<&Hub>,
) -> Result<Option<Bridge>> {
    let path = directory.join("hutr-extensions/SearchProvider/keeper.json");
    if path.try_exists()? {
        fs::remove_file(&path)?;
    }
    let Some(hub) = hub else {
        return Ok(None);
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    let host = listener.local_addr()?.to_string();
    let mut secret = Zeroizing::new([0u8; 32]);
    SystemRandom::new()
        .fill(&mut *secret)
        .map_err(|_| anyhow::anyhow!("Ошибка генератора KeePass"))?;
    let auth = format!("Bearer {}", STANDARD.encode(digest(&SHA256, &*secret)));
    let key = LessSafeKey::new(
        UnboundKey::new(&AES_256_GCM, &*secret)
            .map_err(|_| anyhow::anyhow!("Ошибка ключа KeePass"))?,
    );
    let channel = Arc::new(Channel {
        profile,
        host,
        auth,
        key,
        pending: Mutex::default(),
        hub: hub.clone(),
    });
    let router = Router::new()
        .route("/prompt", post(begin))
        .route("/result", post(poll))
        .route("/cancel", post(cancel))
        .layer(DefaultBodyLimit::max(1024))
        .with_state(Arc::downgrade(&channel));
    let parent = path.parent().unwrap();
    fs::create_dir_all(parent)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    serde_json::to_writer(
        file.as_file_mut(),
        &json!({"host":channel.host,"key":STANDARD.encode(&*secret)}),
    )?;
    file.flush()?;
    file.persist_noclobber(&path)?;
    let file = tempfile::TempPath::try_from_path(path)?;
    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    Ok(Some(Bridge {
        port,
        _channel: channel,
        task,
        _file: file,
    }))
}

#[cfg(test)]
#[path = "../../tests/unit/vault_bridge.rs"]
mod tests;
