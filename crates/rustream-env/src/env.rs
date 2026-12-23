//! `DesktopEnv`: implementación del trait `Env` de stremio-core para escritorio.
//!
//! - Red: `reqwest` (HTTPS con rustls).
//! - Almacenamiento: un archivo JSON por clave en la carpeta de datos de la app.
//! - Tareas: un runtime de tokio; las secuenciales pasan por una cola de una sola tarea.
//! - Sin telemetría: `flush_analytics` no envía nada.

use std::collections::HashMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use chrono::{DateTime, Utc};
use futures::future::{self, BoxFuture};
use futures::FutureExt;
use serde::{Deserialize, Serialize};
use stremio_core::models::ctx::Ctx;
use stremio_core::models::streaming_server::StreamingServer;
use stremio_core::runtime::{ConditionalSend, Env, EnvError, EnvFutureExt, TryEnvFuture};
use stremio_core::types::remote_config::ClientInfo;
use tokio::sync::mpsc;

use crate::catalog_cache::CatalogCache;

struct State {
    runtime: tokio::runtime::Runtime,
    http: reqwest::Client,
    storage_dir: PathBuf,
    sequential: mpsc::UnboundedSender<BoxFuture<'static, ()>>,
    log_fetch: bool,
    catalogs: CatalogCache,
    writes: Mutex<HashMap<PathBuf, Arc<tokio::sync::Mutex<u64>>>>,
    recovered: Mutex<Vec<Recovered>>,
}

/// Un archivo de datos que no se pudo leer al abrir y quedó apartado (`.damaged`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recovered {
    /// Se usó la copia de la última vez que la app abrió bien.
    FromCopy,
    /// No había una copia que sirviera: esos datos empiezan de cero.
    Lost,
}

/// Lo que se espera para conectarse y sin recibir nada, para que un addon colgado no deje la
/// pantalla cargando para siempre. Algunos addons tardan bastante en juntar las fuentes.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const READ_TIMEOUT: Duration = Duration::from_secs(60);

static STATE: OnceLock<State> = OnceLock::new();

/// Error al inicializar el entorno.
#[derive(Debug)]
pub struct InitError(pub String);

impl std::fmt::Display for InitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for InitError {}

/// Entorno de escritorio para stremio-core. Se inicializa una sola vez con [`DesktopEnv::init`].
pub struct DesktopEnv;

impl DesktopEnv {
    /// Prepara la red, la carpeta de almacenamiento y el runtime de tareas.
    /// Llamar una sola vez, antes de crear el runtime de stremio-core.
    ///
    /// `catalog_dir`: dónde se guarda la copia de los catálogos (ver [`CatalogCache`]).
    pub fn init(storage_dir: PathBuf, catalog_dir: PathBuf) -> Result<(), InitError> {
        std::fs::create_dir_all(&storage_dir).map_err(|e| {
            InitError(format!(
                "no se pudo crear la carpeta de datos {}: {e}",
                storage_dir.display()
            ))
        })?;
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .thread_name("rustream-core")
            .enable_all()
            .build()
            .map_err(|e| InitError(format!("no se pudo crear el runtime de tareas: {e}")))?;
        let http = reqwest::Client::builder()
            .user_agent(concat!("RustreamPlayer/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(CONNECT_TIMEOUT)
            .read_timeout(READ_TIMEOUT)
            .build()
            .map_err(|e| InitError(format!("no se pudo crear el cliente HTTP: {e}")))?;

        // Cola de tareas secuenciales: una sola tarea las ejecuta en orden.
        let (sequential, mut rx) = mpsc::unbounded_channel::<BoxFuture<'static, ()>>();
        runtime.spawn(async move {
            while let Some(task) = rx.recv().await {
                task.await;
            }
        });

        let state = State {
            runtime,
            http,
            storage_dir,
            sequential,
            log_fetch: std::env::var_os("RUSTREAM_LOG_FETCH").is_some(),
            catalogs: CatalogCache::new(catalog_dir),
            writes: Mutex::default(),
            recovered: Mutex::default(),
        };
        STATE
            .set(state)
            .map_err(|_| InitError("DesktopEnv ya estaba inicializado".into()))
    }

    /// Llama a `notify` cuando un catálogo que se mostró de la copia guardada tiene cambios.
    pub fn on_catalogs_changed(notify: impl Fn() + Send + Sync + 'static) {
        state().catalogs.on_change(notify);
    }

    /// Los archivos de datos dañados que se encontraron al abrir.
    pub fn recovered() -> Vec<Recovered> {
        state()
            .recovered
            .lock()
            .map(|r| r.clone())
            .unwrap_or_default()
    }

    /// Carpeta donde se guardan los datos.
    pub fn storage_dir() -> &'static Path {
        &state().storage_dir
    }

    /// Ejecuta una tarea en el runtime de tareas (para el resto de la app).
    pub fn spawn<F: Future<Output = ()> + Send + 'static>(future: F) {
        state().runtime.spawn(future);
    }

    /// Ejecuta una tarea y espera su resultado, bloqueando el hilo actual.
    /// No usar desde dentro de una tarea del runtime.
    pub fn block_on<F: Future>(future: F) -> F::Output {
        state().runtime.block_on(future)
    }

    /// Cliente HTTP compartido (por ejemplo, para descargar pósters).
    pub fn http() -> &'static reqwest::Client {
        &state().http
    }
}

fn state() -> &'static State {
    STATE
        .get()
        .expect("DesktopEnv::init() tiene que llamarse antes de usar el entorno")
}

fn storage_path(key: &str) -> PathBuf {
    // Las claves de stremio-core son simples ("profile", "library_recent"...); por las dudas
    // se reemplaza cualquier carácter que no sea seguro para un nombre de archivo.
    let safe: String = key
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    state().storage_dir.join(format!("{safe}.json"))
}

async fn download(request: reqwest::RequestBuilder, url: &str) -> Result<Vec<u8>, EnvError> {
    let response = request.send().await.map_err(fetch_error)?;
    let status = response.status();
    if !status.is_success() {
        return Err(EnvError::Fetch(format!(
            "unexpected HTTP status {status} from {url}"
        )));
    }
    Ok(response.bytes().await.map_err(fetch_error)?.to_vec())
}

fn parse<T: for<'de> Deserialize<'de>>(bytes: &[u8]) -> Result<T, EnvError> {
    serde_json::from_slice(bytes).map_err(|e| EnvError::Serde(e.to_string()))
}

/// Copia de un archivo de datos, de la última vez que la app abrió bien.
fn copy_path(path: &Path) -> PathBuf {
    path.with_extension("json.bak")
}

/// Lee un archivo de datos. Si está dañado (un corte de luz, un disco lleno) lo aparta y usa la
/// copia; si tampoco sirve, es como si no existiera: la app tiene que abrir igual.
async fn read_storage<T: for<'de> Deserialize<'de>>(
    path: &Path,
) -> std::io::Result<(Option<T>, Option<Recovered>)> {
    let bytes = match tokio::fs::read(path).await {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((None, None)),
        Err(e) => return Err(e),
    };
    let copy = copy_path(path);
    if let Ok(value) = serde_json::from_slice(&bytes) {
        let _ = tokio::fs::write(&copy, &bytes).await;
        return Ok((Some(value), None));
    }
    tokio::fs::rename(path, path.with_extension("json.damaged")).await?;
    let saved = tokio::fs::read(&copy).await.unwrap_or_default();
    match serde_json::from_slice(&saved) {
        Ok(value) => {
            write_storage(path, &saved).await?;
            Ok((Some(value), Some(Recovered::FromCopy)))
        }
        Err(_) => Ok((None, Some(Recovered::Lost))),
    }
}

/// Escritura atómica: primero a un archivo temporal, que tiene que haber llegado al disco antes
/// de reemplazar al anterior.
async fn write_storage(path: &Path, json: &[u8]) -> std::io::Result<()> {
    use tokio::io::AsyncWriteExt;
    let tmp = path.with_extension("json.tmp");
    let mut file = tokio::fs::File::create(&tmp).await?;
    file.write_all(json).await?;
    file.sync_all().await?;
    drop(file);
    tokio::fs::rename(&tmp, path).await
}

fn fetch_error(e: impl std::fmt::Display) -> EnvError {
    EnvError::Fetch(e.to_string())
}

impl Env for DesktopEnv {
    fn fetch<IN, OUT>(request: http::Request<IN>) -> TryEnvFuture<OUT>
    where
        IN: Serialize + ConditionalSend + 'static,
        OUT: for<'de> Deserialize<'de> + ConditionalSend + 'static,
    {
        let (parts, body) = request.into_parts();
        let url = parts.uri.to_string();
        if state().log_fetch {
            eprintln!("[fetch] {} {url}", parts.method);
        }
        let method = match reqwest::Method::from_bytes(parts.method.as_str().as_bytes()) {
            Ok(method) => method,
            Err(e) => return future::err(fetch_error(e)).boxed_env(),
        };
        let mut builder = state().http.request(method, &url);
        for (name, value) in parts.headers.iter() {
            builder = builder.header(name.as_str(), value.as_bytes());
        }
        match serde_json::to_string(&body) {
            Ok(json) if json != "null" && parts.method != http::Method::GET => {
                builder = builder
                    .header(reqwest::header::CONTENT_TYPE, "application/json")
                    .body(json);
            }
            Ok(_) => {}
            Err(e) => return future::err(EnvError::Serde(e.to_string())).boxed_env(),
        }
        let catalogs = &state().catalogs;
        let saved_at = (parts.method == http::Method::GET)
            .then(|| catalogs.path(&url))
            .flatten();
        let Some(path) = saved_at else {
            return async move { parse(&download(builder, &url).await?) }.boxed_env();
        };
        async move {
            let saved = catalogs.read(&path).await;
            if let Some(saved) = saved.as_ref().filter(|s| s.usable) {
                if let Ok(value) = parse::<OUT>(&saved.bytes) {
                    if !saved.fresh {
                        let old = saved.bytes.clone();
                        state().runtime.spawn(async move {
                            let Ok(new) = download(builder, &url).await else {
                                return;
                            };
                            if parse::<OUT>(&new).is_ok() {
                                catalogs.write(&path, &new).await;
                                if new != old {
                                    catalogs.changed().await;
                                }
                            }
                        });
                    }
                    return Ok(value);
                }
            }
            match download(builder, &url).await {
                Ok(bytes) => {
                    let value = parse(&bytes)?;
                    catalogs.write(&path, &bytes).await;
                    Ok(value)
                }
                // Sin conexión (o con el addon caído): mejor lo último que se bajó que nada.
                Err(error) => saved.and_then(|s| parse(&s.bytes).ok()).ok_or(error),
            }
        }
        .boxed_env()
    }

    fn fetch_text(request: http::Request<()>) -> TryEnvFuture<String> {
        let url = request.uri().to_string();
        let builder = state().http.get(&url);
        async move {
            let response = builder.send().await.map_err(fetch_error)?;
            if !response.status().is_success() {
                return Err(EnvError::Fetch(format!(
                    "unexpected HTTP status {} from {url}",
                    response.status()
                )));
            }
            response.text().await.map_err(fetch_error)
        }
        .boxed_env()
    }

    fn get_storage<T>(key: &str) -> TryEnvFuture<Option<T>>
    where
        T: for<'de> Deserialize<'de> + ConditionalSend + 'static,
    {
        let path = storage_path(key);
        async move {
            let (value, recovered) = read_storage(&path)
                .await
                .map_err(|e| EnvError::StorageReadError(format!("{}: {e}", path.display())))?;
            if let (Some(recovered), Ok(mut all)) = (recovered, state().recovered.lock()) {
                eprintln!(
                    "rustream-env: {} estaba dañado: {recovered:?}",
                    path.display()
                );
                all.push(recovered);
            }
            Ok(value)
        }
        .boxed_env()
    }

    fn set_storage<T: Serialize>(key: &str, value: Option<&T>) -> TryEnvFuture<()> {
        let path = storage_path(key);
        // Se serializa ya, porque `value` es una referencia que no puede viajar a la tarea.
        let json = match value.map(serde_json::to_vec).transpose() {
            Ok(json) => json,
            Err(e) => return future::err(EnvError::Serde(e.to_string())).boxed_env(),
        };
        // Dos escrituras de la misma clave pueden correr a la vez: van de a una y, si la más nueva
        // ya terminó, la vieja no la pisa.
        static ORDER: AtomicU64 = AtomicU64::new(1);
        let order = ORDER.fetch_add(1, Ordering::Relaxed);
        let lock = state()
            .writes
            .lock()
            .map(|mut writes| writes.entry(path.clone()).or_default().clone())
            .unwrap_or_default();
        async move {
            let mut last = lock.lock().await;
            if *last > order {
                return Ok(());
            }
            *last = order;
            match json {
                Some(json) => write_storage(&path, &json).await,
                None => match tokio::fs::remove_file(&path).await {
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                    other => other,
                },
            }
            .map_err(|e| EnvError::StorageWriteError(format!("{}: {e}", path.display())))
        }
        .boxed_env()
    }

    fn exec_concurrent<F: Future<Output = ()> + ConditionalSend + 'static>(future: F) {
        state().runtime.spawn(future);
    }

    fn exec_sequential<F: Future<Output = ()> + ConditionalSend + 'static>(future: F) {
        if state().sequential.send(future.boxed()).is_err() {
            eprintln!("rustream-env: la cola de tareas secuenciales está cerrada");
        }
    }

    fn now() -> DateTime<Utc> {
        Utc::now()
    }

    fn flush_analytics() -> stremio_core::runtime::EnvFuture<'static, ()> {
        // Sin telemetría.
        future::ready(()).boxed_env()
    }

    fn client_info() -> ClientInfo {
        ClientInfo {
            platform: "rustream-desktop".into(),
            os: Some(std::env::consts::OS.into()),
            app_version: Some(env!("CARGO_PKG_VERSION").into()),
            ..Default::default()
        }
    }

    fn analytics_context(
        _ctx: &Ctx,
        _streaming_server: &StreamingServer,
        _path: &str,
    ) -> serde_json::Value {
        serde_json::Value::Null
    }

    #[cfg(debug_assertions)]
    fn log(message: String) {
        if std::env::var_os("RUSTREAM_LOG_CORE").is_some() {
            eprintln!("[core] {message}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn damaged_files_fall_back_to_the_copy() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.json");
        let read = || read_storage::<Vec<u32>>(&path);
        assert_eq!(read().await.unwrap(), (None, None));

        write_storage(&path, b"[1,2]").await.unwrap();
        assert_eq!(read().await.unwrap(), (Some(vec![1, 2]), None));

        // Cortado a la mitad: se usa la copia y queda arreglado.
        std::fs::write(&path, b"[1,2").unwrap();
        let recovered = (Some(vec![1, 2]), Some(Recovered::FromCopy));
        assert_eq!(read().await.unwrap(), recovered);
        assert_eq!(read().await.unwrap(), (Some(vec![1, 2]), None));
        assert_eq!(
            std::fs::read(path.with_extension("json.damaged")).unwrap(),
            b"[1,2"
        );

        // Sin una copia que sirva, se empieza de cero.
        std::fs::write(&path, b"").unwrap();
        std::fs::write(copy_path(&path), b"x").unwrap();
        assert_eq!(read().await.unwrap(), (None, Some(Recovered::Lost)));
        assert_eq!(read().await.unwrap(), (None, None));
    }
}
