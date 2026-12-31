use hutr_core::model::{web_url, Emulation, ProfileSettings, StepAction};
use hutr_fingerprint::privacy;
use anyhow::{bail, ensure, Context, Result};
use fs2::FileExt;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashMap},
    fs::{File, OpenOptions},
    path::{Path, PathBuf},
    sync::{atomic::{AtomicU64, Ordering}, Arc, Mutex},
    time::Duration,
};
use tokio::{
    sync::{broadcast, mpsc, oneshot, watch, Mutex as AsyncMutex},
    time::{sleep, timeout},
};
mod scenario_target;
mod copilot;
pub(crate) mod synchronizer;
pub mod viewer;
mod webdriver_browser;
mod webdriver_capabilities;
pub(crate) use webdriver_capabilities::{DriverPlan, DriverRequest};
mod webdriver_dialog;
pub use webdriver_dialog::AlertCommand;
pub(crate) use webdriver_dialog::PromptBehavior;
mod webdriver_navigation;
mod webdriver_input_navigation;
mod webdriver_input;
mod webdriver_print;
mod webdriver_window;
pub use webdriver_window::{WindowCommand, WindowRect};
pub use webdriver_navigation::Navigation;
pub(crate) use webdriver_navigation::PageLoadStrategy;
mod webdriver_script;
mod webdriver_timeouts;
pub(crate) use webdriver_timeouts::DriverTimeouts;
mod webdriver_keys;
mod webdriver_upload;
use webdriver_browser::dom_function;
pub use webdriver_browser::DriverError;

use tokio::process::{Child as ProcessChild, Command};
#[cfg(windows)]
mod windows_pipe;
#[cfg(windows)]
mod taskbar;

enum BrowserChild {
    #[cfg(windows)]
    Native(windows_pipe::Child),
    #[cfg(unix)]
    Native(ProcessChild),
    Launcher(ProcessChild),
}

#[derive(Debug)]
pub(crate) struct StartupTabError {
    pub(crate) page: Option<usize>,
    cause: anyhow::Error,
}

impl std::fmt::Display for StartupTabError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.page {
            Some(n) => write!(out, "Стартовая страница №{n}. {}", self.cause),
            None => write!(out, "Первая вкладка Chromium. {}", self.cause),
        }
    }
}

impl std::error::Error for StartupTabError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(self.cause.as_ref())
    }
}

impl BrowserChild {
    fn running(&mut self) -> bool {
        match self {
            Self::Native(child) => child.try_wait().is_ok_and(|status| status.is_none()),
            Self::Launcher(child) => child.try_wait().is_ok_and(|status| status.is_none()),
        }
    }

    async fn wait(&mut self) -> std::io::Result<()> {
        match self {
            Self::Native(child) => child.wait().await.map(|_| ()),
            Self::Launcher(child) => child.wait().await.map(|_| ()),
        }
    }

    async fn kill(&mut self) -> std::io::Result<()> {
        match self {
            Self::Native(child) => child.kill().await,
            Self::Launcher(child) => child.kill().await,
        }
    }

    async fn finish(&mut self) {
        let grace = if matches!(self, Self::Launcher(_)) { 30 } else { 4 };
        if !matches!(timeout(Duration::from_secs(grace), self.wait()).await, Ok(Ok(()))) {
            let _ = self.kill().await;
        }
    }
}

type Pending = Mutex<HashMap<u64, oneshot::Sender<Value>>>;
const MAX_CDP_MESSAGE: usize = 64 * 1024 * 1024;

struct PendingCall<'a> {
    pending: &'a Pending,
    id: u64,
}

impl Drop for PendingCall<'_> {
    fn drop(&mut self) { self.pending.lock().unwrap().remove(&self.id); }
}

#[derive(Clone)]
struct Cdp {
    tx: mpsc::Sender<Vec<u8>>,
    pending: Arc<Pending>,
    events: broadcast::Sender<Value>,
    dialogs: Arc<std::sync::OnceLock<webdriver_dialog::Dialogs>>,
    input_navigation: Arc<webdriver_input_navigation::Monitor>,
    next: Arc<AtomicU64>,
    closed: watch::Sender<bool>,
}

impl Cdp {
    fn channel() -> (Self, mpsc::Receiver<Vec<u8>>) {
        let (tx, rx) = mpsc::channel(128);
        let (events, _) = broadcast::channel(256);
        let (closed, _) = watch::channel(false);
        (Self { tx, pending: Arc::new(Mutex::new(HashMap::new())), events, dialogs: Default::default(), input_navigation: Default::default(), next: Arc::new(AtomicU64::new(1)), closed }, rx)
    }

    fn receive(&self, message: Value) {
        if let Some(id) = message.get("id").and_then(Value::as_u64) {
            if let Some(sender) = self.pending.lock().unwrap().remove(&id) {
                let _ = sender.send(message);
            }
        } else {
            if let Some(dialogs) = self.dialogs.get() {
                dialogs.observe(&message);
                self.input_navigation.observe(&message);
                if message["method"].as_str().is_some_and(|method| method.starts_with("Page.")) {
                    return;
                }
            }
            let _ = self.events.send(message);
        }
    }

    async fn call(&self, session: Option<&str>, method: &str, params: Value) -> Result<Value> {
        self.call_with_timeout(session, method, params, Duration::from_secs(20)).await
    }

    fn encode_command(&self, session: Option<&str>, method: &str, params: Value) -> Result<(u64, Vec<u8>)> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let mut request = json!({"id":id,"method":method,"params":params});
        if let Some(session) = session {
            request["sessionId"] = json!(session);
        }
        let mut frame = serde_json::to_vec(&request)?;
        ensure!(frame.len() <= MAX_CDP_MESSAGE, "Сообщение CDP превышает 64 МиБ");
        frame.push(0);
        Ok((id, frame))
    }

    async fn send_without_reply(&self, session: &str, method: &str, params: Value) -> Result<()> {
        let (_, frame) = self.encode_command(Some(session), method, params)?;
        ensure!(!*self.closed.borrow(), "Соединение CDP закрыто");
        timeout(Duration::from_secs(20), self.tx.send(frame)).await
            .context("Chromium не принял команду вовремя")?
            .map_err(|_| anyhow::anyhow!("Соединение CDP закрыто"))
    }

    async fn click(&self, session: &str, point: &Value) -> Result<()> {
        let event = |name, buttons| self.encode_command(Some(session), "Input.dispatchMouseEvent", json!({
            "type":name, "x":point[0], "y":point[1], "button":"left", "buttons":buttons, "clickCount":1
        }));
        let (down, mut pair) = event("mousePressed", 1)?;
        let (up, release) = event("mouseReleased", 0)?;
        pair.extend(release);
        let (press_tx, press_rx) = oneshot::channel();
        let (release_tx, release_rx) = oneshot::channel();
        {
            let mut pending = self.pending.lock().unwrap();
            ensure!(!*self.closed.borrow(), "Соединение CDP закрыто");
            pending.insert(down, press_tx);
            pending.insert(up, release_tx);
        }
        let _down = PendingCall { pending: &self.pending, id: down };
        let _up = PendingCall { pending: &self.pending, id: up };
        timeout(Duration::from_secs(20), async {
            self.tx.send(pair).await.map_err(|_| anyhow::anyhow!("Соединение CDP закрыто"))?;
            let replies = tokio::try_join!(press_rx, release_rx).context("Соединение CDP закрыто")?;
            for reply in [replies.0, replies.1] {
                if let Some(error) = reply.get("error") { bail!("Ошибка нажатия. {}", error["message"]); }
            }
            Ok(())
        }).await.context("Chromium не подтвердил нажатие вовремя")?
    }

    async fn call_with_timeout(&self, session: Option<&str>, method: &str, params: Value, deadline: Duration) -> Result<Value> {
        let (id, frame) = self.encode_command(session, method, params)?;
        let (tx, rx) = oneshot::channel();
        {
            let mut pending = self.pending.lock().unwrap();
            ensure!(!*self.closed.borrow(), "Соединение CDP закрыто");
            pending.insert(id, tx);
        }
        let _pending = PendingCall { pending: &self.pending, id };
        let result = timeout(deadline, async {
            self.tx.send(frame).await.map_err(|_| anyhow::anyhow!("Соединение CDP закрыто"))?;
            rx.await.context("Соединение CDP закрыто")
        }).await;
        let response = result.context("Chromium не ответил вовремя")??;
        if let Some(error) = response.get("error") {
            bail!("{method}: {}", error["message"].as_str().unwrap_or("Ошибка Chromium"));
        }
        Ok(response["result"].clone())
    }
}

async fn launcher_diagnostics(mut stderr: impl tokio::io::AsyncRead + Unpin, latest: watch::Sender<Option<String>>) {
    use tokio::io::AsyncReadExt;
    const LIMIT: usize = 512;
    let mut buffer = [0; 4096];
    let mut line = Vec::with_capacity(LIMIT);
    let record = |bytes: &[u8]| {
        if bytes.starts_with(b"Hutr isolated session: ") {
            let diagnostic: String = String::from_utf8_lossy(bytes).trim_end().chars()
                .filter(|ch| !ch.is_control() && !matches!(*ch, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
                .collect();
            latest.send_replace(Some(diagnostic));
        } else if bytes.starts_with(b"isolated-session.py: error: unrecognized arguments: --camera-bytes")
            || bytes.starts_with(b"isolated-session.py: error: unrecognized arguments: --microphone-bytes") {
            latest.send_replace(Some("Для файловой камеры и микрофона обновите Hutr-Runtime до версии с поддержкой медиа".into()));
        }
    };
    while let Ok(count) = stderr.read(&mut buffer).await {
        if count == 0 { break; }
        if latest.is_closed() {
            let _ = tokio::io::copy(&mut stderr, &mut tokio::io::sink()).await;
            return;
        }
        for part in buffer[..count].split_inclusive(|byte| *byte == b'\n') {
            let content = part.strip_suffix(b"\n").unwrap_or(part);
            line.extend_from_slice(&content[..content.len().min(LIMIT - line.len())]);
            if content.len() < part.len() {
                record(&line);
                line.clear();
            }
        }
    }
    record(&line);
}

pub enum SessionPage {
    Diagnostics,
    #[cfg(test)]
    Media,
}

pub struct Browser {
    viewer_tabs: Option<Arc<Mutex<viewer::Tabs>>>,
    driver_tab: Mutex<String>,
    driver_frame: Mutex<Option<String>>,
    driver_uploads: Mutex<webdriver_upload::Uploads>,
    driver_input: AsyncMutex<HashMap<String, webdriver_input::InputState>>,
    driver_timeouts: Mutex<DriverTimeouts>,
    driver_context: Option<String>,
    cdp: Cdp,
    child: AsyncMutex<Option<BrowserChild>>,
    tabs: Arc<Mutex<BTreeMap<String, String>>>,
    tab_changes: watch::Sender<()>,
    errors: Arc<Mutex<Vec<String>>>,
    profile_lock: Mutex<Option<File>>,
}

impl Drop for Browser {
    fn drop(&mut self) {
        self.cdp.closed.send_replace(true);
        if let Some(mut child @ BrowserChild::Launcher(_)) = self.child.get_mut().take() {
            if let Ok(runtime) = tokio::runtime::Handle::try_current() {
                let lock = self.profile_lock.get_mut().unwrap().take();
                runtime.spawn(async move {
                    child.finish().await;
                    drop(lock);
                });
            }
        }
    }
}

impl Browser {
    pub(crate) fn lock_profile(directory: &Path) -> Result<File> {
        std::fs::create_dir_all(directory)?;
        let lock = OpenOptions::new().create(true).truncate(false).read(true).write(true).open(directory.join(".hutr.lock"))?;
        FileExt::try_lock_exclusive(&lock).context("Профиль уже запущен другим процессом")?;
        Ok(lock)
    }

    fn media_path(root: &Path, file: &str) -> Result<PathBuf> {
        let root = root.canonicalize().context("Не удалось открыть каталог media")?;
        let path = root.join(file).canonicalize().with_context(|| format!("Не удалось открыть media/{file}"))?;
        ensure!(path.starts_with(&root) && path.is_file(), "Ожидается файл из каталога media");
        Ok(path)
    }

    #[cfg(test)]
    pub async fn start_isolated(command: std::process::Command, directory: &Path, media_directory: &Path, settings: &ProfileSettings) -> Result<Self> {
        Self::start_isolated_locked(command, Self::lock_profile(directory)?, media_directory, settings, None, Default::default()).await
    }

    pub(crate) async fn start_isolated_locked(mut command: std::process::Command, lock: File, media_directory: &Path, settings: &ProfileSettings, bundle: Option<File>, services: crate::isolation::relay::Services) -> Result<Self> {
        use tokio::io::AsyncReadExt;
        let relay = services.configure(&mut command);
        if settings.virtual_media {
            command.arg("--virtual-media");
        }
        let mut sources = Vec::new();
        if let Some(file) = bundle {
            let size = file.metadata()?.len();
            command.arg("--session-bytes").arg(size.to_string());
            sources.push((tokio::fs::File::from_std(file), size));
        }
        if let Some(emulation) = &settings.emulation {
            settings.validate()?;
            for (name, ext, _) in emulation.media_files() {
                let path = Self::media_path(media_directory, name)?;
                let mut options = std::fs::OpenOptions::new();
                options.read(true);
                #[cfg(unix)]
                std::os::unix::fs::OpenOptionsExt::custom_flags(&mut options, libc::O_NOFOLLOW | libc::O_NONBLOCK);
                #[cfg(windows)]
                std::os::windows::fs::OpenOptionsExt::custom_flags(&mut options, windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT);
                let file = options.open(path).context("Не удалось прочитать выбранный медиаисточник")?;
                let meta = file.metadata()?;
                #[cfg(windows)]
                ensure!(std::os::windows::fs::MetadataExt::file_attributes(&meta) & windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT == 0,
                    "Источник media не должен быть точкой повторной обработки");
                ensure!(meta.is_file() && (1..=crate::media_import::OUTPUT_LIMIT).contains(&meta.len()), "Размер подготовленного файла media должен быть от 1 байта до 2 ГиБ");
                command.arg(if ext == "y4m" { "--camera-bytes" } else { "--microphone-bytes" }).arg(meta.len().to_string());
                sources.push((tokio::fs::File::from_std(file), meta.len()));
            }
        }
        let mut command = Command::from(command);
        command.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped()).kill_on_drop(true);
        let mut child = command.spawn().context("Не удалось запустить изолированный Chromium")?;
        let input = child.stdout.take().context("Нет выходного канала CDP")?;
        let mut output = child.stdin.take().context("Нет входного канала CDP")?;
        let stderr = child.stderr.take().context("Нет канала диагностики изолированного Chromium")?;
        let (sender, diagnostic) = watch::channel(None);
        let reader = tokio::spawn(launcher_diagnostics(stderr, sender));
        let startup = async {
            for (file, length) in sources {
                let copied = timeout(Duration::from_secs(300), tokio::io::copy(&mut file.take(length), &mut output)).await
                    .context("Истекло время передачи файлов профиля")?.context("Не удалось передать файлы профиля. Проверьте версию Hutr-Runtime")?;
                ensure!(copied == length, "Файл профиля укорочен во время передачи");
            }
            let cdp = if relay {
                let (reader, writer) = tokio::io::split(services.connect(input, output));
                pipe_channel(reader, writer)
            } else {
                pipe_channel(input, output)
            };
            Self::initialize(BrowserChild::Launcher(child), cdp, lock, settings, None).await
        }.await;
        match startup {
            Ok(browser) => Ok(browser),
            Err(error) => {
                let _ = timeout(Duration::from_secs(1), reader).await;
                let message = diagnostic.borrow().clone();
                Err(match message { Some(message) => error.context(message), None => error })
            }
        }
    }

    #[cfg(test)]
    pub async fn start(binary: &Path, directory: &Path, media_directory: &Path, settings: &ProfileSettings, gateway: Option<std::net::SocketAddr>, headless: bool) -> Result<Self> {
        let lock = Self::lock_profile(directory)?;
        Self::start_locked(binary, directory, lock, media_directory, settings, &[], gateway, headless).await
    }

    #[cfg(test)]
    pub(crate) async fn start_locked(binary: &Path, directory: &Path, lock: File, media_directory: &Path, settings: &ProfileSettings, local_extensions: &[std::path::PathBuf], gateway: Option<std::net::SocketAddr>, headless: bool) -> Result<Self> {
        Self::start_with_folders(binary,directory,lock,media_directory,settings,local_extensions,gateway,headless,None,&[]).await
    }

    pub(crate) async fn start_with_folders(binary: &Path, directory: &Path, lock: File, media_directory: &Path, settings: &ProfileSettings, local_extensions: &[std::path::PathBuf], gateway: Option<std::net::SocketAddr>, headless: bool, folders:Option<&Path>,bookmarks:&[hutr_core::Bookmark]) -> Result<Self> {
        if let Some(root)=folders {
            hutr_core::workspace::prepare(root)?;
            hutr_fingerprint::chromium_prefs::apply_with_folders(directory,settings,Some(root),bookmarks)?;
        }else{hutr_fingerprint::chromium_prefs::apply_with_folders(directory, settings, None, bookmarks)?;}
        let mut extensions = privacy::create_extensions(&directory.join("hutr-extensions"), &settings.privacy.clone().unwrap_or_default(), settings.emulation.as_ref(), None, true)?;
        extensions.extend(privacy::content_rules(&directory.join("hutr-extensions"), settings)?);
        extensions.push(hutr_fingerprint::chromium_prefs::search_extension(directory, settings,bookmarks)?);
        extensions.extend_from_slice(local_extensions);
        let mut command = std::process::Command::new(binary);
        if let Some(root)=folders {hutr_core::workspace::environment(&mut command,root);}
        #[cfg(target_os = "linux")]
        if settings.emulation.as_ref().is_some_and(|settings| settings.bluetooth_devices.is_some()) {
            command.arg("--enable-features=WebBluetooth");
        }
        if let Some(emulation) = &settings.emulation {
            if let Some(cores) = emulation.cpu_cores {
                command.arg(format!("--num-raster-threads={cores}"));
            }
            if let Some(name) = &emulation.device_name {
                command.arg(format!("--device-name={name}"));
            }
            if emulation.disable_webgl {
                command.arg("--disable-webgl");
            }
            if let Some(flags) = &emulation.launch_flags {
                for flag in flags {
                    if !flag.starts_with("--disable-blink-features=") {
                        command.arg(flag);
                    }
                }
            }
            if emulation.media_files().next().is_some() {
                settings.validate()?;
                for (file, _, flag) in emulation.media_files() {
                    let path = Self::media_path(media_directory, file)?;
                    command.arg(format!("{flag}={}", path.to_str().context("Путь к файлу media должен быть в Unicode")?));
                }
                command.arg("--use-fake-device-for-media-stream");
            }
        }
        if settings.virtual_media && !settings.emulation.as_ref().is_some_and(|e| e.media_files().next().is_some()) {
            command.arg("--use-fake-device-for-media-stream");
        }
        let blink_features = collect_disabled_blink_features(settings.emulation.as_ref());
        command.arg(format!("--user-data-dir={}", directory.display()))
            .args(["--no-first-run", "--no-default-browser-check", "--disable-background-networking", "--no-startup-window", "--profile-directory=Default"])
            .arg(format!("--disable-blink-features={}", blink_features.join(",")))
            .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        if std::env::var("HUTR_CHROMIUM_DEBUG").as_deref() == Ok("1") {
            command.stderr(std::process::Stdio::inherit());
        }
        if headless {
            command.arg("--headless");
        }
        if let Some(address) = gateway {
            command.arg(format!("--proxy-server=http://{address}"))
                .args(["--proxy-bypass-list=<-loopback>", "--disable-quic"]);
            command.arg("--webrtc-ip-handling-policy=disable_non_proxied_udp");
        } else {
            command.arg("--no-proxy-server");
        }
        if let Some(mode) = settings.emulation.as_ref().and_then(|e| e.webrtc_mode.as_deref()) {
            match mode {
                "disabled" => {
                    command.arg("--webrtc-ip-handling-policy=disable_non_proxied_udp");
                    command.arg("--enforce-webrtc-ip-permission-check");
                }
                "proxy_only" => {
                    command.arg("--webrtc-ip-handling-policy=disable_non_proxied_udp");
                }
                _ => {}
            }
        }
        if let Some([width, height]) = settings.window_size {
            command.arg(format!("--window-size={width},{height}"));
        }
        if settings.privacy.as_ref().is_some_and(|p| p.disable_hardware_acceleration) {
            command.arg("--disable-gpu");
        }
        if !extensions.is_empty() {
            let paths: Vec<_> = extensions.iter().map(|path| path.display().to_string()).collect();
            ensure!(paths.iter().all(|path| !path.contains(',')), "Путь к профилю не должен содержать запятую при включённых расширениях");
            command.arg(format!("--load-extension={}", paths.join(",")));
        }
        let (child, cdp) = launch(command).await?;
        #[cfg(windows)]
        if !headless {
            if let BrowserChild::Native(process) = &child {
                if let Err(error) = taskbar::watch(process.handle(), directory, settings.session_label()) {
                    eprintln!("Панель задач Hutr недоступна: {error}");
                }
            }
        }
        let downloads = folders.filter(|_|headless).map(|p|p.join("Downloads"));
        Self::initialize(child, cdp, lock, settings, downloads.as_deref()).await
    }

    async fn initialize(child: BrowserChild, cdp: Cdp, lock: File, settings: &ProfileSettings, downloads:Option<&Path>) -> Result<Self> {
        let isolated = matches!(child, BrowserChild::Launcher(_));
        let mut browser = Self { cdp, child: AsyncMutex::new(Some(child)), tabs: Arc::new(Mutex::new(BTreeMap::new())),
            viewer_tabs: (isolated && settings.isolated_window).then(Default::default),
            errors: Arc::new(Mutex::new(Vec::new())), driver_tab: Mutex::new(String::new()),
            driver_uploads: Default::default(),
            driver_frame: Mutex::new(None), driver_input: Default::default(), driver_timeouts: Default::default(), driver_context: None,
            tab_changes: watch::Sender::new(()), profile_lock: Mutex::new(Some(lock)) };
        let startup = async {
            if isolated {
                browser.cdp.call_with_timeout(None, "Browser.getVersion", json!({}), Duration::from_secs(120))
                    .await.context("Не удалось дождаться готовности изолированного Chromium")?;
            }
            if let Some(path)=downloads {
                browser.cdp.call(None,"Browser.setDownloadBehavior",json!({
                    "behavior":"allow","downloadPath":path
                })).await.context("Не удалось выбрать каталог загрузок фонового профиля")?;
            }
            browser.initialize_tabs(settings).await
        }.await;
        if let Err(error) = startup {
            browser.stop().await;
            return Err(error);
        }
        Ok(browser)
    }

    async fn initialize_tabs(&mut self, settings: &ProfileSettings) -> Result<()> {
        if let Some(emulation) = &settings.emulation {
            let block_geo = settings.privacy.as_ref().is_some_and(|p| p.block_location);
            let grants = emulation.geolocation_origins.iter().filter(|_| emulation.coordinates.is_some());
            for (origin, setting) in grants.map(|origin| (origin, "granted"))
                .chain(emulation.geolocation_denied_origins.iter().map(|origin| (origin, "denied"))) {
                self.cdp.call(None, "Browser.setPermission", json!({
                    "permission":{"name":"geolocation"}, "setting":setting, "origin":origin
                })).await.context("Не удалось применить разрешение геолокации")?;
            }
            if emulation.coordinates.is_some() && !block_geo {
                let diag_origin = format!("chrome-extension://{}", hutr_core::constants::SESSION_EXTENSION_ID);
                let _ = self.cdp.call(None, "Browser.setPermission", json!({
                    "permission":{"name":"geolocation"}, "setting":"granted", "origin":diag_origin
                })).await;
            }
        }
        if let Some(devices) = settings.emulation.as_ref().and_then(|values| values.bluetooth_devices.as_deref()) {
            configure_bluetooth(&self.cdp, devices).await.context("Не удалось настроить виртуальный Bluetooth")?;
        }
        let needs_pre_attach = settings.emulation.as_ref().is_some_and(|e| {
            e.needs_js_override()
                || e.coordinates.is_some()
                || e.color_scheme.is_some()
                || e.reduced_motion
                || e.forced_colors
        });
        self.watch_tabs(settings.emulation.clone().unwrap_or_default(), needs_pre_attach);
        let target = self.create_initial_tab(needs_pre_attach).await
            .map_err(|cause| StartupTabError { page: None, cause })?;
        self.open_urls(settings.start_urls.clone().unwrap_or_default(), Some(&target)).await
    }

    async fn create_initial_tab(&mut self, wait_for_debugger: bool) -> Result<String> {
        self.cdp.call(None, "Target.setAutoAttach", json!({
            "autoAttach":true,"waitForDebuggerOnStart":wait_for_debugger,"flatten":true,
            "filter":[{"type":"page"},{"exclude":true}]
        })).await?;
        let initial = self.cdp.call(None, "Target.createTarget", json!({"url":"about:blank"})).await?;
        let target = initial["targetId"].as_str().context("Chromium не открыл вкладку")?;
        *self.driver_tab.get_mut().unwrap() = target.to_owned();
        let info = self.cdp.call(None, "Target.getTargetInfo", json!({"targetId":target})).await?;
        self.driver_context = info["targetInfo"]["browserContextId"].as_str().map(str::to_owned);
        self.tab(Some(target)).await?;
        Ok(target.to_owned())
    }

    pub async fn open_urls(&self, urls: Vec<String>, first: Option<&str>) -> Result<()> {
        for (index, value) in urls.into_iter().enumerate() {
            self.open_start_url(index, first, &value).await
                .map_err(|cause| StartupTabError { page: Some(index + 1), cause })?;
        }
        Ok(())
    }

    async fn open_start_url(&self, index: usize, first: Option<&str>, url: &str) -> Result<()> {
        let tab = if index == 0 {
            match first {
                Some(target) => target.to_owned(),
                None => self.default_target().context("Нет стартовой вкладки")?,
            }
        } else {
            let result = self.cdp.call(None, "Target.createTarget", json!({"url":"about:blank"})).await?;
            result["targetId"].as_str().context("Chromium не открыл вкладку")?.to_string()
        };
        self.navigate(Some(&tab), url).await?;
        Ok(())
    }

    fn watch_tabs(&self, emulation: Emulation, wait_for_debugger: bool) {
        let viewer_tabs = self.viewer_tabs.clone();
        let mut receiver = self.cdp.events.subscribe();
        let cdp = self.cdp.clone();
        let mut closed = cdp.closed.subscribe();
        let tabs = self.tabs.clone();
        let changes = self.tab_changes.clone();
        let errors = self.errors.clone();
        tokio::spawn(async move {
            let mut configuring = tokio::task::JoinSet::<(Option<String>, String, Vec<String>)>::new();
            let mut pending = HashMap::new();
            let script = emulation
                .needs_js_override()
                .then(|| Arc::<str>::from(privacy::emulation_script(&emulation)));
            let emulation = Arc::new(emulation);
            loop {
                let message = tokio::select! {
                    _ = closed.changed() => break,
                    result = configuring.join_next(), if !configuring.is_empty() => {
                        if let Some(Ok((target, session, failures))) = result {
                            if pending.remove(&session).is_some() {
                                errors.lock().unwrap().extend(failures);
                                if let Some(target) = target {
                                    tabs.lock().unwrap().insert(target, session);
                                    changes.send_replace(());
                                }
                            }
                        }
                        continue;
                    }
                    message = receiver.recv() => message,
                };
                let event = match message {
                    Ok(event) => event,
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => break,
                };
                let params = &event["params"];
                if let Some(viewer) = &viewer_tabs {
                    if let Some(method @ ("Target.attachedToTarget" | "Target.targetInfoChanged" | "Target.detachedFromTarget")) = event["method"].as_str() {
                        if method == "Target.detachedFromTarget" || params["targetInfo"]["type"] == "page" {
                            viewer.lock().unwrap().update(method, params);
                        }
                    }
                }
                match event["method"].as_str() {
                    Some("Target.attachedToTarget") => {
                        let Some(session) = params["sessionId"].as_str() else { continue };
                        let Some(target) = params["targetInfo"]["targetId"].as_str() else { continue };
                        let kind = params["targetInfo"]["type"].as_str().unwrap_or("page");
                        let is_page = kind == "page";
                        let is_worker = kind == "worker";
                        let target = target.to_owned();
                        let session = session.to_owned();
                        let key = session.clone();
                        let cdp = cdp.clone();
                        let emulation = emulation.clone();
                        let script = script.clone();
                        let worker = configuring.spawn(async move {
                            let mut failures = Vec::new();
                            if is_page {
                                failures = apply_emulation(&cdp, &session, &emulation).await;
                            }
                            if let Some(script) = script.as_deref() {
                                if let Err(error) = attach_emulation(&cdp, &session, script, is_worker).await {
                                    failures.push(format!("Не удалось применить эмуляцию Chromium: {error}"));
                                }
                            }
                            if is_page && cdp.dialogs.get().is_some() {
                                if wait_for_debugger {
                                    let (enabled, _) = tokio::join!(
                                        biased;
                                        cdp.enable_driver_page(&session),
                                        cdp.call(Some(&session), "Runtime.runIfWaitingForDebugger", json!({}))
                                    );
                                    if enabled.is_err() {
                                        failures.push("Не удалось включить диалоги WebDriver для вкладки".into());
                                    }
                                } else if cdp.enable_driver_page(&session).await.is_err() {
                                    failures.push("Не удалось включить диалоги WebDriver для вкладки".into());
                                }
                            } else if wait_for_debugger {
                                let _ = cdp.call(Some(&session), "Runtime.runIfWaitingForDebugger", json!({})).await;
                            }
                            (is_page.then_some(target), session, failures)
                        });
                        pending.insert(key, worker);
                    }
                    Some("Target.detachedFromTarget") => {
                        let session = params["sessionId"].as_str().unwrap_or_default();
                        if let Some(worker) = pending.remove(session) { worker.abort(); }
                        let removed = {
                            let mut tabs = tabs.lock().unwrap();
                            let before = tabs.len();
                            tabs.retain(|_, value| value != session);
                            tabs.len() != before
                        };
                        if removed { changes.send_replace(()); }
                    }
                    _ => {}
                }
            }
        });
    }

    pub fn tabs(&self) -> Vec<String> {
        self.tabs.lock().unwrap().keys().cloned().collect()
    }

    pub(crate) fn tab_count(&self) -> usize {
        self.tabs.lock().unwrap().len()
    }

    pub(crate) fn tab_changes(&self) -> watch::Receiver<()> {
        self.tab_changes.subscribe()
    }

    pub(crate) async fn wait_for_tab_close(&self, target: &str) {
        let mut changes = self.tab_changes();
        let mut closed = self.cdp.closed.subscribe();
        while !*closed.borrow() && self.has_target(target) {
            tokio::select! {
                _ = closed.changed() => break,
                _ = changes.changed() => {}
            }
        }
    }

    pub fn errors(&self) -> Vec<String> { self.errors.lock().unwrap().clone() }

    pub async fn running(&self) -> bool {
        if *self.cdp.closed.borrow() { return false; }
        self.child.lock().await.as_mut().is_some_and(BrowserChild::running)
    }

    async fn page_targets(&self) -> Result<Vec<Value>> {
        let mut targets = self.cdp.call(None, "Target.getTargets", json!({"filter":[{"type":"page"},{"exclude":true}]})).await?;
        let infos = targets["targetInfos"].as_array_mut().context("Chromium не вернул список вкладок")?;
        infos.retain(|info| info["subtype"].as_str().unwrap_or("").is_empty()
            && info["browserContextId"].as_str() == self.driver_context.as_deref());
        Ok(std::mem::take(infos))
    }

    pub(crate) async fn scenario_tabs(&self) -> Result<Vec<Value>> {
        let targets = self.page_targets().await?;
        let ready = self.tabs.lock().unwrap();
        Ok(targets.iter().filter_map(|info| {
            let id = info["targetId"].as_str()?;
            if !ready.contains_key(id) { return None; }
            let title: String = info["title"].as_str().unwrap_or_default().chars()
                .filter(|c| !c.is_control()).take(120).collect();
            Some(json!({"id":id, "title":title}))
        }).collect())
    }

    pub async fn list_tabs(&self) -> Result<Vec<Value>> {
        let targets = self.page_targets().await?;
        let active = self.default_target();
        let ready = self.tabs.lock().unwrap();
        Ok(targets.iter().filter_map(|info| {
            let id = info["targetId"].as_str()?;
            if !ready.contains_key(id) { return None; }
            let title: String = info["title"].as_str().unwrap_or_default().chars()
                .filter(|c| !c.is_control()).take(120).collect();
            let url = info["url"].as_str().unwrap_or_default();
            Some(json!({
                "id": id,
                "title": title,
                "url": url,
                "active": Some(id) == active.as_deref()
            }))
        }).collect())
    }

    pub async fn open_tab(&self, url: Option<&str>, background: bool) -> Result<Value> {
        let target_url = match url.map(str::trim) {
            None | Some("") => format!(
                "chrome-extension://{}/start.html",
                hutr_core::constants::SESSION_EXTENSION_ID
            ),
            Some("about:blank") => "about:blank".into(),
            Some(raw) => web_url(raw)?.to_string(),
        };
        let created = self
            .cdp
            .call(
                None,
                "Target.createTarget",
                json!({"url": target_url, "background": background}),
            )
            .await?;
        let id = created["targetId"]
            .as_str()
            .context("Chromium не вернул идентификатор вкладки")?
            .to_owned();
        self.tab(Some(&id)).await?;
        if !background {
            self.cdp
                .call(None, "Target.activateTarget", json!({"targetId": id}))
                .await?;
            *self.driver_tab.lock().unwrap() = id.clone();
        }
        Ok(json!({"tab": id, "url": target_url, "background": background}))
    }

    pub async fn activate_tab(&self, target: &str) -> Result<Value> {
        ensure!(self.has_target(target), "Вкладка не найдена");
        self.cdp
            .call(None, "Target.activateTarget", json!({"targetId": target}))
            .await?;
        *self.driver_tab.lock().unwrap() = target.to_owned();
        Ok(json!({"tab": target, "activated": true}))
    }

    pub async fn close_tab(&self, target: &str) -> Result<Value> {
        ensure!(self.has_target(target), "Вкладка не найдена");
        ensure!(
            self.tabs.lock().unwrap().len() > 1,
            "Нельзя закрыть единственную вкладку профиля"
        );
        self.cdp
            .call(None, "Target.closeTarget", json!({"targetId": target}))
            .await?;
        timeout(Duration::from_secs(5), async {
            loop {
                let handles = self.window_handles().await?;
                if !handles.iter().any(|h| h == target) {
                    return Ok::<_, anyhow::Error>(());
                }
                sleep(Duration::from_millis(25)).await;
            }
        })
        .await
        .context("Chromium не подтвердил закрытие вкладки")??;
        let replacement = self.tabs.lock().unwrap().keys().next().cloned();
        let mut driver = self.driver_tab.lock().unwrap();
        if *driver == target {
            if let Some(next) = replacement {
                *driver = next;
            }
        }
        Ok(json!({"closed": target}))
    }

    async fn matching_windows(&self, url: Option<&str>) -> Result<Vec<String>> {
        Ok(self.page_targets().await?.iter()
            .filter(|info| url.is_none_or(|value| info["url"] == value))
            .filter_map(|info| info["targetId"].as_str().map(str::to_owned)).collect())
    }

    pub(crate) fn has_target(&self, id: &str) -> bool {
        self.tabs.lock().unwrap().contains_key(id)
    }

    pub(crate) fn has_tabs(&self) -> bool {
        !self.tabs.lock().unwrap().is_empty()
    }

    pub(crate) async fn confirmed_empty(&self) -> bool {
        matches!(timeout(Duration::from_millis(450), self.window_handles()).await, Ok(Ok(handles)) if handles.is_empty())
    }

    async fn window_handles(&self) -> Result<Vec<String>> {
        self.matching_windows(None).await
    }

    async fn current_window(&self) -> Result<String> {
        let handle = self.driver_tab.lock().unwrap().clone();
        if !self.window_handles().await?.contains(&handle) {
            return Err(NoSuchWindow.into());
        }
        Ok(handle)
    }

    pub async fn close_driver_window(&self) -> Result<Vec<String>> {
        let handle = self.current_window().await?;
        self.check_dialog_before_close(&handle).await?;
        self.cdp.call(None, "Target.closeTarget", json!({"targetId":handle})).await?;
        timeout(Duration::from_secs(10), async {
            loop {
                match self.window_handles().await {
                    Ok(handles) if !handles.contains(&handle) => return Ok(handles),
                    Ok(_) => sleep(Duration::from_millis(25)).await,
                    Err(_) if *self.cdp.closed.borrow() && !self.running().await => return Ok(Vec::new()),
                    Err(err) => return Err(err),
                }
            }
        }).await.context("Chromium не подтвердил закрытие вкладки")?
    }

    async fn execute_driver_command(&self, command: DriverCommand) -> Result<Value> {
        let current_session = async { self.tab(Some(&self.current_window().await?)).await };
        match command {
            DriverCommand::Upload(encoded) => self.upload_file(encoded).await,
            DriverCommand::Alert(_) => bail!("Диалог должен обрабатываться диспетчером WebDriver"),
            DriverCommand::Window(command) => self.driver_window(command).await,
            DriverCommand::Handle => Ok(json!(self.current_window().await?)),
            DriverCommand::Handles => Ok(json!(self.window_handles().await?)),
            DriverCommand::Switch(handle) => self.switch_driver_window(&handle).await,
            DriverCommand::NewWindow { separate } => {
                let handle = self.current_window().await?;
                let original = self.cdp.call(None, "Browser.getWindowForTarget", json!({"targetId":handle})).await?;
                let created = self.cdp.call(None, "Target.createTarget", json!({
                    "url":"about:blank","newWindow":separate,"background":true
                })).await?;
                let target = created["targetId"].as_str().context("Chromium не вернул идентификатор вкладки")?;
                let result = async {
                    self.tab(Some(target)).await?;
                    let new = self.cdp.call(None, "Browser.getWindowForTarget", json!({"targetId":target})).await?;
                    let kind = if original["windowId"] == new["windowId"] { "tab" } else { "window" };
                    Ok(json!({"handle":target,"type":kind}))
                }.await;
                if result.is_err() {
                    let _ = self.cdp.call(None, "Target.closeTarget", json!({"targetId":target})).await;
                }
                result
            }
            DriverCommand::Title => self.eval(&current_session.await?, "document.title", None).await,
            DriverCommand::Url => self.eval(&current_session.await?, "location.href", None).await,
            DriverCommand::Source => {
                let session = current_session.await?;
                let (_, world) = self.driver_world(&session).await?;
                self.eval(&session, "new XMLSerializer().serializeToString(document)", Some(world)).await
            }
            DriverCommand::GetTimeouts => Ok(self.driver_timeouts.lock().unwrap().as_json()),
            DriverCommand::SetTimeouts(options) => {
                let mut timeouts = self.driver_timeouts.lock().unwrap();
                *timeouts = timeouts.updated(&options)?;
                Ok(Value::Null)
            }
            DriverCommand::Dom("find", args) => {
                let wait = self.driver_timeouts.lock().unwrap().implicit;
                self.find_with_wait(&current_session.await?, args, wait).await
            }
            DriverCommand::Dom(command, args) => self.dom_command(&current_session.await?, command, args).await,
            DriverCommand::Frame(frame) => self.switch_frame(&current_session.await?, frame).await,
            DriverCommand::ParentFrame => self.parent_frame(&current_session.await?).await,
            DriverCommand::SetPermission { name, state } => self.set_driver_permission(&current_session.await?, &name, &state).await,
            DriverCommand::Execute {script, args, asynchronous} => {
                let session = current_session.await?;
                let (frame, world) = self.driver_world(&session).await?;
                webdriver_script::execute(self, &session, &frame, world, &script, &args, asynchronous).await
            }
            DriverCommand::Screenshot => self.screenshot(&current_session.await?).await.map(Value::String),
            DriverCommand::Print(options) => self.print_page(&current_session.await?, options).await,
            DriverCommand::Actions(body) => self.driver_actions(&current_session.await?, body).await,
            DriverCommand::Navigate(navigation) => self.driver_navigate(&current_session.await?, navigation).await,
        }
    }

    pub async fn stop(&self) {
        let _ = timeout(Duration::from_secs(2), self.cdp.call(None, "Browser.close", json!({}))).await;
        self.cdp.closed.send_replace(true);
        let mut process = self.child.lock().await;
        if let Some(child) = process.as_mut() {
            child.finish().await;
            process.take();
        }
        self.profile_lock.lock().unwrap().take();
    }

    pub(crate) fn default_target(&self) -> Option<String> {
        self.default_tab().map(|(target, _)| target)
    }

    fn default_tab(&self) -> Option<(String, String)> {
        let preferred = self.driver_tab.lock().unwrap().clone();
        let tabs = self.tabs.lock().unwrap();
        tabs.get_key_value(&preferred).or_else(|| tabs.first_key_value())
            .map(|(target, session)| (target.clone(), session.clone()))
    }

    async fn tab(&self, target: Option<&str>) -> Result<String> {
        let mut changes = self.tab_changes();
        let mut closed = self.cdp.closed.subscribe();
        timeout(Duration::from_secs(12), async {
            loop {
                ensure!(!*closed.borrow(), "Браузер закрыт");
                let session = match target {
                    Some(id) => self.tabs.lock().unwrap().get(id).cloned(),
                    None => self.default_tab().map(|(_, session)| session),
                };
                if let Some(session) = session {
                    return Ok(session);
                }
                tokio::select! {
                    _ = closed.changed() => bail!("Браузер закрыт"),
                    _ = changes.changed() => {}
                }
            }
        }).await.context("У профиля нет готовой вкладки")?
    }

    #[cfg(windows)]
    pub async fn show_window(&self) -> Result<()> {
        let child = self.child.lock().await;
        let Some(BrowserChild::Native(process)) = child.as_ref() else { bail!("Окно профиля закрыто"); };
        taskbar::show_window(process.handle())
    }

    pub(crate) async fn open_session_page(&self, page: SessionPage) -> Result<String> {
        let file = match page {
            SessionPage::Diagnostics => "diagnostics.html",
            #[cfg(test)]
            SessionPage::Media => "media.html",
        };
        let url = format!("chrome-extension://{}/{file}", hutr_core::constants::SESSION_EXTENSION_ID);
        let target = match self.matching_windows(Some(&url)).await?.into_iter().next() {
            Some(id) => id,
            None => {
                let page = self.cdp.call(None, "Target.createTarget", json!({"url":url})).await?;
                let id = page["targetId"].as_str().context("Chromium не открыл вкладку Hutr")?.to_owned();
                let session = self.tab(Some(&id)).await?;
                timeout(Duration::from_secs(5), async {
                    loop {
                        let info = self.cdp.call(Some(&session), "Page.getFrameTree", json!({})).await?;
                        let frame = &info["frameTree"]["frame"];
                        ensure!(frame["unreachableUrl"].is_null(), "Проверьте, включено ли расширение Hutr");
                        if frame["url"] == url { return Ok::<_, anyhow::Error>(()); }
                        sleep(Duration::from_millis(50)).await;
                    }
                }).await.context("Не удалось загрузить вкладку. Проверьте расширение Hutr")??;
                id
            }
        };
        self.cdp.call(None, "Target.activateTarget", json!({"targetId":target})).await?;
        Ok(target)
    }

    pub async fn open_start_page(&self,local: Option<&url::Url>) -> Result<()> {
        let start = match local {
            Some(url) if url.scheme()=="file" => url.to_string(),
            _ => format!("chrome-extension://{}/start.html", hutr_core::constants::SESSION_EXTENSION_ID),
        };
        let session = self.tab(Some(&self.current_window().await?)).await?;
        let limit = Duration::from_secs(15);
        timeout(limit, self.perform_navigation(&session, Navigation::Get(start), PageLoadStrategy::Eager, limit))
            .await.context("Истекло время открытия стартовой страницы")?
    }

    pub async fn navigate(&self, target: Option<&str>, value: &str) -> Result<Value> {
        let url = web_url(value)?;
        let session = self.tab(target).await?;
        let result = self.cdp.call(Some(&session), "Page.navigate", json!({"url":url.as_str()})).await?;
        if let Some(message) = result["errorText"].as_str() {
            bail!("Навигация завершилась ошибкой: {message}");
        }
        Ok(json!({"navigated":true}))
    }

    pub async fn get_cookies(&self) -> Result<Vec<Value>> {
        let result = self.cdp.call(None, "Storage.getCookies", json!({})).await?;
        Ok(result["cookies"].as_array().cloned().unwrap_or_default())
    }

    pub async fn clear_cookies(&self) -> Result<()> {
        self.cdp.call(None, "Storage.clearCookies", json!({})).await?;
        Ok(())
    }

    pub async fn eval_in_tab(&self, expression: &str) -> Result<Value> {
        let session = self.tab(None).await?;
        self.eval(&session, expression, None).await
    }

    pub async fn cookies(&self, cookies: Vec<Value>) -> Result<usize> {
        ensure!(cookies.len() <= 5000, "Слишком много куки");
        let mut normalized = Vec::new();
        for (index, cookie) in cookies.into_iter().enumerate() {
            normalized.push(normalize_cookie(cookie).with_context(|| format!("Куки в записи {}", index + 1))?);
        }
        let count = normalized.len();
        self.cdp.call(None, "Storage.setCookies", json!({"cookies":normalized})).await?;
        Ok(count)
    }

    pub async fn cdp_call(&self, tab: Option<&str>, method: &str, params: Value) -> Result<Value> {
        let trimmed = method.trim();
        ensure!(
            !trimmed.is_empty() && trimmed.len() <= 160 && trimmed.contains('.'),
            "Некорректное имя команды CDP"
        );
        if tab == Some("browser") {
            return self.cdp.call(None, trimmed, params).await;
        }
        let session = self.tab(tab).await?;
        self.cdp.call(Some(&session), trimmed, params).await
    }

    pub async fn move_cursor(&self, spec: &hutr_sdk::CursorMoveSpec) -> Result<Value> {
        let session = self.tab(spec.tab.as_deref()).await?;
        let _ = self.cdp.call(Some(&session), "Page.bringToFront", json!({})).await;
        let frames = self.cdp.call(Some(&session), "Page.getFrameTree", json!({})).await?;
        let world = self.cdp.call(Some(&session), "Page.createIsolatedWorld", json!({
            "frameId": frames["frameTree"]["frame"]["id"],
            "worldName": "hutr-ai-cursor"
        })).await?;
        let context = world["executionContextId"].as_i64().context("Нет контекста курсора")?;
        let (tx, ty) = if let Some(selector) = spec.selector.as_deref().filter(|s| !s.trim().is_empty()) {
            ensure!(
                selector.len() <= 1024 && selector != "testid=",
                "Некорректный селектор курсора"
            );
            hutr_core::model::role_selector(selector)?;
            let point = self.eval_target(&session, selector, None, |element| {
                format!("(() => {{ const e={element}; if (!e) throw new Error('Element not found'); e.scrollIntoView({{behavior:'instant',block:'center',inline:'center'}}); const r=e.getBoundingClientRect(); if (!r.width || !r.height) throw new Error('Element not visible'); return [r.x+r.width/2, r.y+r.height/2]; }})()")
            }).await?;
            let x = point[0].as_f64().context("Нет координаты X элемента")?;
            let y = point[1].as_f64().context("Нет координаты Y элемента")?;
            (x, y)
        } else {
            let x = spec.x.context("Укажите selector или координаты x и y")?;
            let y = spec.y.context("Укажите selector или координаты x и y")?;
            ensure!(
                (0.0..=16384.0).contains(&x) && (0.0..=16384.0).contains(&y),
                "Координаты курсора вне допустимого диапазона"
            );
            (x, y)
        };
        let (sx, sy) = match (spec.from_x, spec.from_y) {
            (Some(x), Some(y)) => (x.clamp(0.0, 16384.0), y.clamp(0.0, 16384.0)),
            _ => {
                let prev = self.eval(&session, "globalThis.__hutrCursorPos || [140, 120]", Some(context)).await.unwrap_or_else(|_| json!([140, 120]));
                (prev[0].as_f64().unwrap_or(140.0), prev[1].as_f64().unwrap_or(120.0))
            }
        };
        let show = spec.show_cursor.unwrap_or(true);
        let setup = if show {
            r##"(() => {
  let host = document.getElementById('hutr-ai-cursor-host');
  if (!host) {
    host = document.createElement('div');
    host.id = 'hutr-ai-cursor-host';
    host.style.cssText = 'position:fixed;left:0;top:0;width:0;height:0;pointer-events:none;z-index:2147483647;';
    const shadow = host.attachShadow({ mode: 'closed' });
    const style = document.createElement('style');
    style.textContent = '@keyframes hutrRipple{from{transform:translate(-50%,-50%) scale(0.2);opacity:0.95;}to{transform:translate(-50%,-50%) scale(2.6);opacity:0;}}';
    shadow.appendChild(style);
    const wrap = document.createElement('div');
    wrap.id = 'ptr';
    wrap.style.cssText = 'position:fixed;left:0;top:0;pointer-events:none;will-change:transform;display:flex;align-items:flex-start;gap:4px;filter:drop-shadow(0 0 8px rgba(0,229,255,0.85));';
    wrap.innerHTML = '<svg width="24" height="24" viewBox="0 0 24 24" fill="none"><path d="M4 2L20 11.2L12.6 13.4L9.2 21L4 2Z" fill="#00e5ff" stroke="#101220" stroke-width="1.8" stroke-linejoin="round"/></svg><span style="margin-top:14px;padding:2px 7px;border-radius:999px;background:rgba(16,18,32,0.92);border:1px solid #00e5ff;color:#e6fbff;font:600 11px/1.2 system-ui,-apple-system,sans-serif;white-space:nowrap;">Hutr AI</span>';
    shadow.appendChild(wrap);
    globalThis.__hutrCursorWrap = wrap;
    globalThis.__hutrCursorShadow = shadow;
    (document.documentElement || document.body).appendChild(host);
  }
  globalThis.__hutrMoveOverlay = (x, y) => {
    if (globalThis.__hutrCursorWrap) {
      globalThis.__hutrCursorWrap.style.transform = `translate3d(${x - 4}px, ${y - 2}px, 0)`;
    }
  };
  globalThis.__hutrClickRipple = (x, y) => {
    const shadow = globalThis.__hutrCursorShadow;
    if (!shadow) return;
    const ring = document.createElement('div');
    ring.style.cssText = `position:fixed;left:${x}px;top:${y}px;width:28px;height:28px;border-radius:50%;border:2px solid #a855f7;box-shadow:0 0 12px rgba(168,85,247,0.9);pointer-events:none;animation:hutrRipple 420ms ease-out forwards;`;
    shadow.appendChild(ring);
    setTimeout(() => ring.remove(), 460);
  };
  globalThis.__hutrMoveOverlay(__SX__, __SY__);
  return true;
})()"##
                .replace("__SX__", &sx.to_string())
                .replace("__SY__", &sy.to_string())
        } else {
            "(() => { const h = document.getElementById('hutr-ai-cursor-host'); if (h) h.remove(); return true; })()".to_owned()
        };
        let _ = self.eval(&session, &setup, Some(context)).await;

        let duration_ms = spec.duration_ms.unwrap_or(650).clamp(60, 5000);
        let steps = ((duration_ms / 16) as usize).clamp(8, 180);
        let dx = tx - sx;
        let dy = ty - sy;
        let ox = (-dy * 0.18).clamp(-90.0, 90.0);
        let oy = (dx * 0.18).clamp(-90.0, 90.0);
        let c1x = sx + dx * 0.28 + ox;
        let c1y = sy + dy * 0.28 + oy;
        let c2x = sx + dx * 0.72 + ox * 0.6;
        let c2y = sy + dy * 0.72 + oy * 0.6;
        let step_delay = Duration::from_millis((duration_ms / steps as u64).max(8));

        for i in 1..=steps {
            let u = i as f64 / steps as f64;
            let t = u * u * (3.0 - 2.0 * u);
            let inv = 1.0 - t;
            let px = inv * inv * inv * sx
                + 3.0 * inv * inv * t * c1x
                + 3.0 * inv * t * t * c2x
                + t * t * t * tx;
            let py = inv * inv * inv * sy
                + 3.0 * inv * inv * t * c1y
                + 3.0 * inv * t * t * c2y
                + t * t * t * ty;
            self.cdp.call(
                Some(&session),
                "Input.dispatchMouseEvent",
                json!({"type":"mouseMoved","x":px,"y":py,"button":"none","buttons":0}),
            ).await?;
            if show {
                let _ = self.eval(
                    &session,
                    &format!("globalThis.__hutrMoveOverlay && globalThis.__hutrMoveOverlay({px:.2}, {py:.2})"),
                    Some(context),
                ).await;
            }
            sleep(step_delay).await;
        }
        let _ = self.eval(
            &session,
            &format!("globalThis.__hutrCursorPos = [{tx:.2}, {ty:.2}]"),
            Some(context),
        ).await;
        if spec.click {
            if show {
                let _ = self.eval(
                    &session,
                    &format!("globalThis.__hutrClickRipple && globalThis.__hutrClickRipple({tx:.2}, {ty:.2})"),
                    Some(context),
                ).await;
            }
            self.cdp.call(
                Some(&session),
                "Input.dispatchMouseEvent",
                json!({"type":"mousePressed","x":tx,"y":ty,"button":"left","buttons":1,"clickCount":1}),
            ).await?;
            sleep(Duration::from_millis(28)).await;
            self.cdp.call(
                Some(&session),
                "Input.dispatchMouseEvent",
                json!({"type":"mouseReleased","x":tx,"y":ty,"button":"left","buttons":0,"clickCount":1}),
            ).await?;
        }
        let scroll_y = spec.scroll_y.clamp(-5000, 5000);
        if scroll_y != 0 {
            let dy_tick = scroll_y as f64 / 8.0;
            for _ in 0..8 {
                self.cdp.call(
                    Some(&session),
                    "Input.dispatchMouseEvent",
                    json!({"type":"mouseWheel","x":tx,"y":ty,"deltaX":0,"deltaY":dy_tick}),
                ).await?;
                sleep(Duration::from_millis(22)).await;
            }
        }
        Ok(json!({
            "from": [sx, sy],
            "to": [tx, ty],
            "steps": steps,
            "clicked": spec.click,
            "scrolledY": scroll_y,
            "overlay": show
        }))
    }

    pub async fn execute(&self, target: Option<&str>, step: &StepAction, screenshots: &Path) -> Result<Value> {
        if let StepAction::Open { url } = step {
            return self.navigate(target, url).await;
        }
        let session = self.tab(target).await?;
        match step {
            StepAction::Open { .. } => unreachable!(),
            StepAction::Wait { selector } => {
                loop {
                    if self.eval_target(&session, selector, None, |element| format!("Boolean({element})")).await? == json!(true) {
                        return Ok(json!(true));
                    }
                    sleep(Duration::from_millis(100)).await;
                }
            }
            StepAction::Check { selector, condition, expected } => {
                let args = format!("{}, {}", serde_json::to_string(condition)?, serde_json::to_string(expected)?);
                let frames = self.cdp.call(Some(&session), "Page.getFrameTree", json!({})).await?;
                let world = self.cdp.call(Some(&session), "Page.createIsolatedWorld", json!({
                    "frameId":frames["frameTree"]["frame"]["id"],"worldName":"hutr-scenario-check"
                })).await?;
                let context = world["executionContextId"].as_i64().context("Нет контекста проверки")?;
                loop {
                    let result = self.eval_target(&session, selector, Some(context), |element| {
                        format!("({})(() => ({element}), {args})", include_str!("scenario_check.js"))
                    }).await?;
                    ensure!(result != "invalid_selector", "Некорректный CSS-селектор проверки");
                    if result == true {
                        return Ok(json!({"matched":true, "condition":condition}));
                    }
                    sleep(Duration::from_millis(100)).await;
                }
            }
            StepAction::Read { selector } => {
                self.eval_target(&session, selector, None, |element| format!("({element})?.textContent ?? null")).await
            }
            StepAction::Fill { selector, value } => {
                let value = serde_json::to_string(value)?;
                self.eval_target(&session, selector, None, |element| format!("(() => {{ const e={element}; if (!e || !('value' in e)) throw new Error('Field not found'); e.focus(); const setter=Object.getOwnPropertyDescriptor(Object.getPrototypeOf(e),'value')?.set; if (setter) setter.call(e,{value}); else e.value={value}; e.dispatchEvent(new Event('input',{{bubbles:true}})); e.dispatchEvent(new Event('change',{{bubbles:true}})); return true; }})()")).await
            }
            StepAction::Click { selector } => {
                let point = self.eval_target(&session, selector, None, |element| format!("(() => {{ const e={element}; if (!e) throw new Error('Element not found'); e.scrollIntoView({{block:'center',inline:'center'}}); const r=e.getBoundingClientRect(); if (!r.width || !r.height) throw new Error('Element not visible'); return [r.x+r.width/2,r.y+r.height/2]; }})()")).await?;
                self.cdp.click(&session, &point).await?;
                Ok(json!(true))
            }
            StepAction::Screenshot => {
                use base64::{engine::general_purpose::STANDARD, Engine};
                let data = self.scenario_screenshot(&session).await?;
                tokio::fs::create_dir_all(screenshots).await?;
                let path = screenshots.join(format!("{}.png", uuid::Uuid::new_v4()));
                tokio::fs::write(&path, STANDARD.decode(data)?).await?;
                Ok(json!({"path":path}))
            }
        }
    }

    async fn screenshot(&self, session: &str) -> Result<String> {
        let output = self.cdp.call(Some(session), "Page.captureScreenshot", json!({"format":"png"})).await?;
        Ok(output["data"].as_str().context("Chromium не вернул изображение")?.to_owned())
    }

    async fn eval(&self, session: &str, expression: &str, context: Option<i64>) -> Result<Value> {
        let mut params = json!({"expression":expression,"returnByValue":true,"awaitPromise":true});
        if let Some(context) = context {
            params["contextId"] = json!(context);
        }
        let value = self.cdp.call(Some(session), "Runtime.evaluate", params).await?;
        ensure!(value.get("exceptionDetails").is_none(), "JavaScript: {}", value["exceptionDetails"]["text"].as_str().unwrap_or("ошибка выполнения"));
        Ok(value["result"]["value"].clone())
    }
}

async fn configure_bluetooth(cdp: &Cdp, devices: &[hutr_core::model::BluetoothDevice]) -> Result<()> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    cdp.call(None, "BluetoothEmulation.enable", json!({"state":"powered-on","leSupported":true})).await?;
    let mut values = HashMap::new();
    for device in devices {
        let address = device.address.to_ascii_uppercase();
        cdp.call(None, "BluetoothEmulation.simulatePreconnectedPeripheral", json!({
            "address":address, "name":device.name, "knownServiceUuids":device.services.keys().collect::<Vec<_>>(), "manufacturerData":[]
        })).await?;
        for (service, characteristics) in &device.services {
            let added = cdp.call(None, "BluetoothEmulation.addService", json!({"address":address,"serviceUuid":service})).await?;
            let id = added["serviceId"].as_str().context("Chromium не вернул идентификатор сервиса")?;
            for (uuid, data) in characteristics {
                let added = cdp.call(None, "BluetoothEmulation.addCharacteristic", json!({
                    "serviceId":id, "characteristicUuid":uuid, "properties":{"read":true}
                })).await?;
                let key = added["characteristicId"].as_str().context("Chromium не вернул идентификатор характеристики")?;
                values.insert(key.to_owned(), STANDARD.encode(data));
            }
        }
    }
    let mut events = cdp.events.subscribe();
    let mut closed = cdp.closed.subscribe();
    let cdp = cdp.clone();
    tokio::spawn(async move {
        loop {
            let message = tokio::select! {
                _ = closed.changed() => break,
                message = events.recv() => match message {
                    Ok(value) => value,
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => break,
                },
            };
            let params = &message["params"];
            let (method, response) = match message["method"].as_str() {
                Some("BluetoothEmulation.gattOperationReceived") => ("BluetoothEmulation.simulateGATTOperationResponse",
                    json!({"address":params["address"],"type":params["type"],"code":0})),
                Some("BluetoothEmulation.characteristicOperationReceived") => {
                    let id = params["characteristicId"].as_str().unwrap_or_default();
                    let data = values.get(id).filter(|_| params["type"] == "read");
                    let mut response = json!({"characteristicId":id,"type":params["type"],"code":if data.is_some() {0} else {3}});
                    if let Some(data) = data { response["data"] = json!(data); }
                    ("BluetoothEmulation.simulateCharacteristicOperationResponse", response)
                }
                _ => continue,
            };
            let _ = cdp.call(None, method, response).await;
        }
    });
    Ok(())
}

pub enum DriverCommand {
    Upload(String),
    Alert(AlertCommand),
    Dom(&'static str, Value),
    Frame(Value),
    ParentFrame,
    SetPermission { name: String, state: String },
    Execute { script: String, args: Vec<Value>, asynchronous: bool },
    GetTimeouts,
    SetTimeouts(Value),
    Handle,
    Handles,
    Switch(String),
    NewWindow { separate: bool },
    Window(WindowCommand),
    Navigate(Navigation),
    Url,
    Title,
    Source,
    Screenshot,
    Print(Value),
    Actions(Option<Value>),
}

#[derive(Debug)]
pub struct NoSuchWindow;

impl std::fmt::Display for NoSuchWindow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Окно WebDriver закрыто или принадлежит другой сессии")
    }
}

impl std::error::Error for NoSuchWindow {}

fn element_expression(selector: &str) -> Result<String> {
    ensure!(!selector.is_empty() && selector.len() <= 1024, "Недопустимый селектор");
    if let Some(value) = selector.strip_prefix("testid=") {
        return Ok(format!("Array.from(document.querySelectorAll('[data-testid]')).find(e=>e.getAttribute('data-testid')==={})", serde_json::to_string(value)?));
    }
    Ok(format!("document.querySelector({})", serde_json::to_string(selector)?))
}

fn normalize_cookie(input: Value) -> Result<Value> {
    let name = input["name"].as_str().context("Нет имени")?;
    let value = input["value"].as_str().context("Нет значения")?;
    ensure!(!name.is_empty() && name.len() + value.len() <= 4096, "Недопустимый размер");
    let mut result = json!({"name":name,"value":value});
    if let Some(url) = input["url"].as_str() {
        result["url"] = json!(web_url(url)?.as_str());
    } else {
        let domain = input["domain"].as_str().context("Нет URL или домена")?;
        let path = input["path"].as_str().context("Нет пути")?;
        ensure!(path.starts_with('/') && !domain.is_empty(), "Некорректный домен или путь");
        result["domain"] = json!(domain);
        result["path"] = json!(path);
    }
    for key in ["secure", "httpOnly"] {
        if let Some(value) = input[key].as_bool() { result[key] = json!(value); }
    }
    if let Some(value) = input["expires"].as_f64().or_else(|| input["expirationDate"].as_f64()) {
        if value > 0.0 { result["expires"] = json!(value); }
    }
    if let Some(value) = input["sameSite"].as_str() {
        let normalized = match value.to_ascii_lowercase().as_str() {
            "strict" => Some("Strict"), "lax" => Some("Lax"), "none" | "no_restriction" => Some("None"),
            "unspecified" => None, _ => bail!("Некорректный SameSite"),
        };
        if let Some(value) = normalized { result["sameSite"] = json!(value); }
    }
    Ok(result)
}

async fn attach_emulation(cdp: &Cdp, session: &str, script: &str, is_worker: bool) -> Result<()> {
    if is_worker {
        let value = cdp.call_with_timeout(Some(session), "Runtime.evaluate", json!({"expression":script}),
            Duration::from_secs(5)).await?;
        ensure!(value.get("exceptionDetails").is_none(), "Chromium отклонил эмуляцию воркера");
        return Ok(());
    }
    cdp.call(Some(session), "Target.setAutoAttach", json!({
        "autoAttach":true,"waitForDebuggerOnStart":true,"flatten":true,
        "filter":[{"type":"worker"},{"type":"iframe"},{"exclude":true}]
    })).await?;
    cdp.call(Some(session), "Page.addScriptToEvaluateOnNewDocument", json!({
        "source":script,"runImmediately":true
    })).await?;
    Ok(())
}

async fn apply_emulation(cdp: &Cdp, session: &str, settings: &Emulation) -> Vec<String> {
    let mut commands = Vec::new();
    if settings.user_agent.is_some() || settings.language.is_some() || settings.operating_system.is_some() || settings.target_browser.is_some() {
        let browser = if settings.operating_system.is_some() || settings.user_agent.is_none() || settings.target_browser.is_some() {
            cdp.call(None, "Browser.getVersion", json!({})).await.unwrap_or_default()
        } else {
            Value::Null
        };
        let version = browser["product"].as_str().and_then(|product| product.split_once('/')).map(|(_, version)| version);
        let major = version.and_then(|version| version.split('.').next());
        let target_browser = settings.effective_browser();
        let system_agent = settings.operating_system.map(|os| hutr_core::presets::build_user_agent(target_browser, os, version));
        let user_agent = settings.user_agent.as_deref().or(system_agent.as_deref()).or(browser["userAgent"].as_str());
        if let Some(user_agent) = user_agent {
            let mut params = json!({"userAgent":user_agent});
            if let Some(language) = &settings.language { params["acceptLanguage"] = json!(language); }
            if let Some(os) = settings.operating_system {
                params["platform"] = json!(os.platform());
                if target_browser.is_chromium() && os != hutr_core::model::BrowserOs::Ios {
                    if let Some((version, major)) = version.zip(major) {
                        params["userAgentMetadata"] = os.client_hints_for(target_browser, version, major, settings.cpu_architecture.as_deref(), settings.mobile || os.is_mobile());
                    }
                }
            }
            if let Some(metadata) = &settings.user_agent_metadata { params["userAgentMetadata"] = metadata.clone(); }
            commands.push(("Emulation.setUserAgentOverride", params));
        }
    }
    if let Some(locale) = &settings.locale { commands.push(("Emulation.setLocaleOverride", json!({"locale":locale}))); }
    if let Some(timezone) = &settings.timezone { commands.push(("Emulation.setTimezoneOverride", json!({"timezoneId":timezone}))); }
    let is_mobile = settings.mobile || settings.operating_system.is_some_and(hutr_core::model::BrowserOs::is_mobile);
    if let Some([width, height]) = settings.viewport.or_else(|| is_mobile.then_some(settings.screen).flatten()) {
        let [screen_width, screen_height] = settings.screen.unwrap_or([width, height]);
        commands.push(("Emulation.setDeviceMetricsOverride", json!({
            "width":width,"height":height,"screenWidth":screen_width,"screenHeight":screen_height,
            "deviceScaleFactor":settings.scale.unwrap_or(1.0),"mobile":is_mobile
        })));
    }
    if settings.touch || is_mobile { commands.push(("Emulation.setTouchEmulationEnabled", json!({"enabled":true,"maxTouchPoints":5}))); }
    if let Some([latitude, longitude]) = settings.coordinates {
        let geo = &settings.geolocation_options;
        let mut position = json!({"latitude":latitude,"longitude":longitude,"accuracy":geo.accuracy.unwrap_or(100.0)});
        for (key, value) in [("altitude", geo.altitude), ("altitudeAccuracy", geo.altitude_accuracy),
                             ("speed", geo.speed), ("heading", geo.heading)] {
            if let Some(value) = value {
                position[key] = json!(value);
            }
        }
        commands.push(("Emulation.setGeolocationOverride", position));
    }
    let mut media = Vec::new();
    if let Some(value) = &settings.color_scheme { media.push(json!({"name":"prefers-color-scheme","value":value})); }
    if settings.reduced_motion { media.push(json!({"name":"prefers-reduced-motion","value":"reduce"})); }
    if settings.forced_colors { media.push(json!({"name":"forced-colors","value":"active"})); }
    if !media.is_empty() { commands.push(("Emulation.setEmulatedMedia", json!({"features":media}))); }
    if let Some(value) = settings.logical_cores() { commands.push(("Emulation.setHardwareConcurrencyOverride", json!({"hardwareConcurrency":value}))); }
    let mut errors = Vec::new();
    for (method, params) in commands {
        let target = (!method.starts_with("Browser.")).then_some(session);
        if cdp.call(target, method, params).await.is_err() {
            errors.push(format!("{method}: Chromium отклонил настройку"));
        }
    }
    errors
}

#[cfg(unix)]
async fn launch(mut command: std::process::Command) -> Result<(BrowserChild, Cdp)> {
    use std::os::{fd::{AsRawFd, FromRawFd, OwnedFd}, unix::process::CommandExt};

    fn duplicate(fd: i32) -> Result<OwnedFd> {
        let copy = unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 10) };
        if copy < 0 { return Err(std::io::Error::last_os_error().into()); }
        Ok(unsafe { OwnedFd::from_raw_fd(copy) })
    }

    let (from_browser, browser_output) = std::io::pipe()?;
    let (browser_input, to_browser) = std::io::pipe()?;
    let input = duplicate(browser_input.as_raw_fd())?;
    let output = duplicate(browser_output.as_raw_fd())?;
    command.arg("--remote-debugging-pipe");
    unsafe {
        command.pre_exec(move || {
            if libc::dup2(input.as_raw_fd(), 3) < 0 || libc::dup2(output.as_raw_fd(), 4) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut command = Command::from(command);
    let child = command.kill_on_drop(true).spawn().context("Не удалось запустить Chromium")?;
    drop(command);
    drop(browser_input);
    drop(browser_output);
    let input = File::from(OwnedFd::from(from_browser));
    let output = File::from(OwnedFd::from(to_browser));
    Ok((BrowserChild::Native(child), file_channel(input, output)))
}

#[cfg(windows)]
async fn launch(command: std::process::Command) -> Result<(BrowserChild, Cdp)> {
    let (child, input, output) = windows_pipe::spawn(command)?;
    Ok((BrowserChild::Native(child), file_channel(input, output)))
}

fn file_channel(input: File, output: File) -> Cdp {
    pipe_channel(tokio::fs::File::from_std(input), tokio::fs::File::from_std(output))
}

fn pipe_channel(
    input: impl tokio::io::AsyncRead + Send + Unpin + 'static,
    mut output: impl tokio::io::AsyncWrite + Send + Unpin + 'static,
) -> Cdp {
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
    let (cdp, mut outgoing) = Cdp::channel();
    let mut input = BufReader::new(input);
    let mut closed = cdp.closed.subscribe();
    let incoming = cdp.clone();
    tokio::spawn(async move {
        let read = async {
            let mut buffer = Vec::new();
            loop {
                buffer.clear();
                let mut frame = (&mut input).take(MAX_CDP_MESSAGE as u64 + 1);
                if frame.read_until(0, &mut buffer).await.is_err() || buffer.pop() != Some(0) { break; }
                let Ok(message) = serde_json::from_slice(&buffer) else { break };
                incoming.receive(message);
            }
        };
        let write = async {
            while let Some(frame) = outgoing.recv().await {
                if output.write_all(&frame).await.is_err() || output.flush().await.is_err() { break; }
            }
        };
        tokio::select! { _ = read => {}, _ = write => {}, _ = closed.changed() => {} }
        incoming.closed.send_replace(true);
        incoming.pending.lock().unwrap().clear();
    });
    cdp
}

pub(crate) fn collect_disabled_blink_features(emulation: Option<&Emulation>) -> Vec<String> {
    let mut features = vec!["AutomationControlled".to_owned()];
    let mut push_unique = |item: &str| {
        let trimmed = item.trim();
        if !trimmed.is_empty() && !features.iter().any(|existing| existing == trimmed) {
            features.push(trimmed.to_owned());
        }
    };
    if let Some(emulation) = emulation {
        if let Some(flags) = &emulation.launch_flags {
            for flag in flags {
                if let Some(raw) = flag.strip_prefix("--disable-blink-features=") {
                    for part in raw.split(',') {
                        push_unique(part);
                    }
                }
            }
        }
        if emulation.disable_webgpu {
            push_unique("WebGPU");
        }
    }
    features
}

pub(crate) fn clean_auth_command(
    binary: &Path,
    directory: &Path,
    gateway: Option<std::net::SocketAddr>,
    folders: Option<&Path>,
    url: &str,
) -> std::process::Command {
    let mut command = std::process::Command::new(binary);
    if let Some(root) = folders {
        hutr_core::workspace::environment(&mut command, root);
    }
    command
        .arg(format!("--user-data-dir={}", directory.display()))
        .args(["--profile-directory=Default", "--no-first-run", "--no-default-browser-check"]);
    if let Some(address) = gateway {
        command
            .arg(format!("--proxy-server=http://{address}"))
            .args(["--proxy-bypass-list=<-loopback>", "--disable-quic"]);
    }
    command
        .arg(url)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    command
}

pub fn find_system_chrome() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        for variable in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
            if let Some(base) = std::env::var_os(variable) {
                let path = PathBuf::from(base).join(r"Google\Chrome\Application\chrome.exe");
                if path.is_absolute() && path.is_file() {
                    return Some(path);
                }
            }
        }
        None
    }
    #[cfg(target_os = "macos")]
    {
        let system_app = PathBuf::from("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome");
        if system_app.is_file() {
            return Some(system_app);
        }
        if let Some(home) = dirs::home_dir() {
            let user_app = home.join("Applications/Google Chrome.app/Contents/MacOS/Google Chrome");
            if user_app.is_file() {
                return Some(user_app);
            }
        }
        None
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        for path in [
            "/usr/bin/google-chrome",
            "/usr/bin/google-chrome-stable",
            "/usr/local/bin/google-chrome",
        ] {
            let candidate = PathBuf::from(path);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        None
    }
}

pub fn find_chromium() -> Result<PathBuf> {
    if let Some(value) = std::env::var_os("HUTR_CHROMIUM") {
        ensure!(!value.is_empty(), "HUTR_CHROMIUM не задан");
        return Ok(value.into());
    }
    if let Some(directory) = std::env::current_exe()?.parent() {
        let executable = if cfg!(windows) { "chrome.exe" } else { "chrome" };
        let bundled = directory.join("chromium").join(executable);
        if bundled.is_file() {
            return Ok(bundled);
        }
    }
    #[cfg(windows)]
    {
        if let Some(base) = std::env::var_os("LOCALAPPDATA") {
            let installed = PathBuf::from(base).join(r"Programs\Hutr Browser\chromium\chrome.exe");
            if installed.is_absolute() && installed.is_file() { return Ok(installed); }
        }
        for variable in ["LOCALAPPDATA", "ProgramW6432", "ProgramFiles", "ProgramFiles(x86)"] {
            if let Some(base) = std::env::var_os(variable) {
                let path = PathBuf::from(base).join(r"Chromium\Application\chrome.exe");
                if path.is_absolute() && path.is_file() { return Ok(path); }
            }
        }
        bail!("Chromium не найден. Положите папку chromium из комплекта Hutr рядом с hutr-browser.exe или задайте полный путь к Chromium в HUTR_CHROMIUM");
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(dir) = std::env::current_exe()?.parent() {
            let bundled = dir.join("../Resources/chromium/Chromium.app/Contents/MacOS/Chromium");
            if bundled.is_file() { return Ok(bundled); }
        }
        if let Some(home) = dirs::home_dir() {
            let user_chromium = home.join("Applications/Chromium.app/Contents/MacOS/Chromium");
            if user_chromium.is_file() { return Ok(user_chromium); }
        }
        for path in [
            "/Applications/Chromium.app/Contents/MacOS/Chromium",
            "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
            "/Applications/Ungoogled Chromium.app/Contents/MacOS/Chromium",
            "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
            "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
        ] {
            if Path::new(path).is_file() { return Ok(PathBuf::from(path)); }
        }
        bail!("Chromium не найден. Установите Chromium или Google Chrome в /Applications или задайте путь в HUTR_CHROMIUM");
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        for path in ["/usr/bin/chromium", "/usr/bin/chromium-browser", "/usr/local/bin/chromium", "/usr/local/bin/chrome"] {
            if Path::new(path).is_file() { return Ok(PathBuf::from(path)); }
        }
        bail!("Переустановите Hutr Browser или укажите путь к Chromium в HUTR_CHROMIUM");
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/engine.rs"]
mod tests;

#[cfg(test)]
#[path = "../../../../tests/unit/media_library.rs"]
mod media_library;
