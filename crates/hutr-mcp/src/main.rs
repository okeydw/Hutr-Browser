use anyhow::Result;
use std::path::PathBuf;

fn main() -> Result<()> {
    let exe = std::env::current_exe()?;
    let override_dir = std::env::var_os("HUTR_DATA_DIR").map(PathBuf::from);
    let data = hutr_core::paths::data_directory(&exe, override_dir)?;
    hutr_mcp::serve(&data)
}
