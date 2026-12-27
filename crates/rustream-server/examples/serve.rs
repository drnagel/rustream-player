//! Arranca el servidor solo, para probarlo con curl o mpv.
//!
//! `cargo run -p rustream-server --example serve -- /carpeta/de/cache`
//! (`RUSTREAM_IDLE_SECS=10` cierra los torrents inactivos a los 10 segundos;
//! `RUSTREAM_MIN_FREE_MB=200` deja siempre ese espacio libre, como en RustreamTV;
//! `RUSTREAM_SPLIT=1` guarda en partes si el disco no admite huecos;
//! `RUSTREAM_LAN_IP=192.168.1.5` abre también el puerto de la red local, como para un Chromecast)

fn main() -> anyhow::Result<()> {
    // Registro de librqbit con RUST_LOG (por ejemplo, RUST_LOG=librqbit=debug).
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .with_writer(std::io::stderr)
        .init();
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
    // Para simular una conexión lenta.
    config.download_limit = std::env::var("RUSTREAM_LIMIT_KBPS")
        .ok()
        .and_then(|s| s.parse::<u32>().ok())
        .map(|kbps| kbps * 1024);
    config.min_free = std::env::var("RUSTREAM_MIN_FREE_MB")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .map_or(0, |mb| mb * 1024 * 1024);
    // En partes si el disco no admite huecos (exFAT, FAT32), como en RustreamTV.
    if std::env::var_os("RUSTREAM_SPLIT").is_some() {
        config.split = rustream_server::Split::IfNeeded;
    }
    let server = rustream_server::start(config)?;
    println!("Escuchando en {}", server.url());
    if let Some(ip) = std::env::var("RUSTREAM_LAN_IP")
        .ok()
        .and_then(|s| s.parse().ok())
    {
        let url = server.lan_url(ip, server.url())?;
        println!("En la red local: {url}{{infoHash}}/{{fileIdx}}");
        let sub = server.lan_subtitle(
            ip,
            "prueba.vtt",
            b"WEBVTT\n\n00:00.000 --> 00:02.000\nHola\n".to_vec(),
        )?;
        println!("Subtítulo de prueba: {sub}");
    }
    loop {
        std::thread::park();
    }
}
