pub mod api;
pub mod commands;
pub mod copilot;
pub mod engine;
pub mod engines;
pub mod error;
pub mod isolation;
pub mod manager;
pub mod media_import;
#[cfg(windows)]
pub mod portable;
pub mod session_registry;
pub mod webdriver;

pub use error::LauncherError;
pub use manager::{Chromium, Control, Manager};
pub use session_registry::SessionRegistry;

use anyhow::Result;

pub async fn wait_for_parent() -> Result<()> {
    let (done, ended) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("hutr-stdin".into())
        .spawn(move || {
            let _ = done.send(std::io::copy(
                &mut std::io::stdin().lock(),
                &mut std::io::sink(),
            ));
        })?;
    tokio::select! {
        result = ended => { result??; }
        result = tokio::signal::ctrl_c() => result?,
    }
    Ok(())
}
