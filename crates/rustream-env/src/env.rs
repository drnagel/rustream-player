//! `DesktopEnv`: implementación del trait `Env` de stremio-core para escritorio.
//!
//! - Red: `reqwest` (HTTPS con rustls).
//! - Almacenamiento: un archivo JSON por clave en la carpeta de datos de la app.
//! - Tareas: un runtime de tokio; las secuenciales pasan por una cola de una sola tarea.
//! - Sin telemetría: `flush_analytics` no envía nada.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use chrono::{DateTime, Utc};
use futures::future::{self, BoxFuture};
use futures::FutureExt;
use serde::{Deserialize, Serialize};
use stremio_core::models::ctx::Ctx;
use stremio_core::models::streaming_server::StreamingServer;
use stremio_core::runtime::{ConditionalSend, Env, EnvError, EnvFutureExt, TryEnvFuture};
use stremio_core::types::remote_config::ClientInfo;
use tokio::sync::mpsc;

struct State {
    runtime: tokio::runtime::Runtime,
    http: reqwest::Client,
    storage_dir: PathBuf,
    sequential: mpsc::UnboundedSender<BoxFuture<'static, ()>>,
    log_fetch: bool,
}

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
    pub fn init(storage_dir: PathBuf) -> Result<(), InitError> {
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
        };
        STATE
            .set(state)
            .map_err(|_| InitError("DesktopEnv ya estaba inicializado".into()))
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
        async move {
            let response = builder.send().await.map_err(fetch_error)?;
            let status = response.status();
            if !status.is_success() {
                return Err(EnvError::Fetch(format!(
                    "código HTTP inesperado {status} en {url}"
                )));
            }
            let bytes = response.bytes().await.map_err(fetch_error)?;
            serde_json::from_slice::<OUT>(&bytes).map_err(|e| EnvError::Serde(e.to_string()))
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
                    "código HTTP inesperado {} en {url}",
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
            match tokio::fs::read(&path).await {
                Ok(bytes) => serde_json::from_slice(&bytes)
                    .map(Some)
                    .map_err(|e| EnvError::StorageReadError(format!("{}: {e}", path.display()))),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(EnvError::StorageReadError(format!(
                    "{}: {e}",
                    path.display()
                ))),
            }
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
        async move {
            match json {
                Some(json) => {
                    // Escritura atómica: primero a un archivo temporal y después se renombra.
                    let tmp = path.with_extension("json.tmp");
                    match tokio::fs::write(&tmp, json).await {
                        Ok(()) => tokio::fs::rename(&tmp, &path).await,
                        Err(e) => Err(e),
                    }
                }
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
