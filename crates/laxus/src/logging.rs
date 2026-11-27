//! Logging via `tracing`, configured by `config/logging.toml`.

use std::path::Path;

use tracing_subscriber::EnvFilter;

use crate::config::Config;

/// Installs the global subscriber once. `RUST_LOG` overrides `logging.level`.
pub fn init(config: &Config, base: &Path) {
    let level = config.string("logging.level", "info");
    let filter = EnvFilter::try_from_env("RUST_LOG").unwrap_or_else(|_| {
        EnvFilter::new(format!("{level},sqlx=warn,hyper=warn,tower_http=info"))
    });
    let channel = config.string("logging.channel", "stdout");
    if channel == "file" {
        let dir = base.join("storage/logs");
        let _ = std::fs::create_dir_all(&dir);
        if let Ok(file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join("laxus.log"))
        {
            let _ = tracing_subscriber::fmt()
                .with_env_filter(filter)
                .with_ansi(false)
                .with_writer(std::sync::Mutex::new(file))
                .try_init();
            return;
        }
    }
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .try_init();
}
