use super::*;
use serde_json::Value;
use anyhow::{Context, ensure};
use reqwest::{Client, Method};
use std::{process::Command, time::Duration};

fn build_distro_launcher(id: Uuid) -> Result<Command> {
    let variable = |name| std::env::var(name).with_context(|| format!("Set {name} to the absolute path in Hutr-Build"));
    let windows = std::env::var_os("SystemRoot").context("SystemRoot is missing")?;
    let mut command = Command::new(PathBuf::from(windows).join("System32/wsl.exe"));
    command.env_remove("WSLENV").args(["--distribution", "Hutr-Build", "--user", "hutrbuild", "--cd", "/", "--exec",
        "/usr/bin/env", "-i", "HOME=/home/hutrbuild", "PATH=/usr/sbin:/usr/bin:/sbin:/bin", "/usr/bin/python3", "-ESB"])
        .arg(variable("HUTR_TEST_LAUNCHER")?)
        .arg("--profile").arg(id.to_string())
        .arg("--socket").arg(variable("HUTR_TEST_SOCKET")?)
        .arg("--ctr").arg(variable("HUTR_TEST_CTR")?)
        .arg("--state").arg(variable("HUTR_TEST_STATE")?);
    Ok(command)
}

struct HttpTest {
    http: Client,
    origin: String,
    token: String,
}

impl HttpTest {
    async fn request(&self, method: Method, path: &str, body: Option<Value>, status: StatusCode) -> Result<Value> {
        let mut req = self.http.request(method, format!("{}{path}", self.origin)).bearer_auth(&self.token);
        if let Some(body) = body { req = req.json(&body); }
        let response = req.send().await?;
        let actual = response.status();
        let value: Value = response.json().await?;
        ensure!(actual == status, "{path} returned {actual}, expected {status}: {value}");
        Ok(value)
    }

    async fn rpc(&self, body: Value) -> Result<Value> {
        self.request(Method::POST, "/api/v1", Some(body), StatusCode::OK).await
    }

    async fn profile(&self, runtime: &str) -> Result<String> {
        let result = self.rpc(json!({"method":"save","entity":"profile","value":{
            "name":format!("Test {runtime}"),"settings":{"runtime":runtime}
        }})).await?;
        Ok(result["id"].as_str().context("Missing profile UUID")?.to_owned())
    }

    async fn open(&self, profile: &str) -> Result<String> {
        let body = json!({"capabilities":{"alwaysMatch":{"browserName":"chrome","hutr:profileId":profile}}});
        let result = self.request(Method::POST, "/webdriver/session", Some(body), StatusCode::OK).await?;
        ensure!(result["value"]["capabilities"]["hutr:profileId"] == profile, "Incorrect session owner: {result}");
        Ok(result["value"]["sessionId"].as_str().context("Missing session ID")?.to_owned())
    }

    async fn run(&self) -> Result<()> {
        let denied = self.http.get(format!("{}/webdriver/status", self.origin)).send().await?;
        ensure!(denied.status() == StatusCode::UNAUTHORIZED, "Missing token was accepted");
        let local = self.profile("local").await?;
        let isolated = self.profile("isolated").await?;
        eprintln!("Disposable profile {isolated}");
        let host_session = format!("/webdriver/session/{}", self.open(&local).await?);
        let guest_session = format!("/webdriver/session/{}", self.open(&isolated).await?);
        let sessions = self.rpc(json!({"method":"state"})).await?["sessions"].clone();
        ensure!(sessions[&local]["runtime"] == "local" && sessions[&isolated]["runtime"] == "isolated"
            && sessions[&isolated]["route"] == "offline", "Unexpected running profiles: {sessions}");
        let url = format!("{guest_session}/execute/sync");
        let setup = json!({"script": "const b = document.createElement('button'); document.body.append(b); window.clicks = 0; b.onclick = () => ++window.clicks; b.click(); return [navigator.platform, window.clicks];", "args":[]});
        let result = self.request(Method::POST, &url, Some(setup), StatusCode::OK).await?;
        ensure!(result["value"][0].as_str().is_some_and(|p| p.starts_with("Linux")) && result["value"][1] == 1,
            "Expected one click inside Linux Chromium: {result}");
        let count = self.request(Method::POST, &url, Some(json!({"script":"return window.clicks","args":[]})), StatusCode::OK).await?;
        ensure!(count["value"] == 1, "The action ran more than once");
        self.request(Method::DELETE, &guest_session, None, StatusCode::OK).await?;
        let stale = self.request(Method::GET, &format!("{guest_session}/url"), None, StatusCode::NOT_FOUND).await?;
        ensure!(stale["value"]["error"] == "invalid session id", "Stale session accepted: {stale}");
        let host = self.request(Method::POST, &format!("{host_session}/execute/sync"), Some(json!({
            "script":"return [navigator.platform, typeof window.clicks]","args":[]
        })), StatusCode::OK).await?;
        ensure!(host["value"][0].as_str().is_some_and(|p| p.starts_with("Win")) && host["value"][1] == "undefined",
            "Local Chromium was interrupted or shared a page with the guest: {host}");
        self.request(Method::DELETE, &host_session, None, StatusCode::OK).await?;
        ensure!(self.rpc(json!({"method":"state"})).await?["sessions"] == json!({}), "Session remained after quit");
        Ok(())
    }
}

#[tokio::test]
#[ignore = "requires Windows Chromium and Hutr-Runtime or a configured Hutr-Build fixture"]
async fn isolated_profile_over_windows_webdriver() -> Result<()> {
    let data = tempfile::tempdir()?;
    let chrome = std::env::var_os("HUTR_CHROMIUM").context("Set HUTR_CHROMIUM to the Windows Chrome executable")?;
    let mut manager = Manager::open(data.path().into(), Some(chrome.into()), true, 2)?;
    if std::env::var_os("HUTR_TEST_LAUNCHER").is_some() {
        Arc::get_mut(&mut manager).context("Manager already shared")?.isolated_launcher = Some(build_distro_launcher);
    }
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let host = listener.local_addr()?.to_string();
    let test = HttpTest { http: Client::builder().no_proxy().timeout(Duration::from_secs(120)).build()?,
        origin: format!("http://{host}"), token: Uuid::new_v4().to_string() };
    let app = App { operations: Default::default(), manager: manager.clone(), host, origin: test.origin.clone(), authorization: format!("Bearer {}", test.token),
        media_dir: data.path().join("media"), media_slots: Arc::new(tokio::sync::Semaphore::new(1)), loopback_only: true };
    let router = Router::new().route("/api/v1", post(rpc)).nest("/webdriver", webdriver::routes(&app)).with_state(app);
    let server = tokio::spawn(async move { axum::serve(listener, router).await });
    let result = test.run().await;
    manager.shutdown().await;
    server.abort();
    result
}
