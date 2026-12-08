//! Arranca el servidor solo, para probarlo con curl o mpv.
//!
//! `cargo run -p rustream-server --example serve -- /carpeta/de/cache`
//! (`RUSTREAM_IDLE_SECS=10` cierra los torrents inactivos a los 10 segundos)

fn main() -> anyhow::Result<()> {
    let dir = std::env::args()
        .nth(1)
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("rustream-cache"));
    let mut config = rustream_server::Config::new(dir);
    // Para probar el cierre de torrents inactivos sin esperar 3 minutos.
    if let Some(secs) = std::env::var("RUSTREAM_IDLE_SECS")
        .ok()
        .and_then(|s| s.parse().ok())
    {
        config.idle_timeout = std::time::Duration::from_secs(secs);
    }
    let server = rustream_server::start(config)?;
    println!("Escuchando en {}", server.url());
    loop {
        std::thread::park();
    }
}
