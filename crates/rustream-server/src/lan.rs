//! Compartir en la red local, para que un Chromecast pueda leer lo que se reproduce.
//!
//! El servidor principal escucha solo en `127.0.0.1`. Mientras se transmite, se abre un segundo
//! puerto en la IP de la red local con rutas que empiezan con una clave al azar:
//!
//! - `GET /{clave}/{infoHash}/{fileIdx}`: lo mismo que la ruta del servidor principal.
//! - `GET /{clave}/sub/{nombre}`: un subtítulo WebVTT que registró la app.
//! - `GET /{clave}/file/{número}`: un archivo de esta computadora que registró la app.
//!
//! Sin la clave no se sirve nada. Las respuestas llevan CORS abierto, que el receptor del
//! Chromecast exige para los subtítulos. Se cierra al dejar de transmitir.

use std::{
    collections::HashMap,
    net::{Ipv4Addr, SocketAddr},
    path::PathBuf,
    sync::{Arc, Mutex},
};

use axum::{
    body::Body,
    extract::{Path, RawQuery, State as AxumState},
    http::{header, HeaderMap, HeaderValue, Method, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::get,
    Router,
};

use crate::{http, State};

type Subtitles = Arc<Mutex<HashMap<String, Vec<u8>>>>;
type Files = Arc<Mutex<Vec<PathBuf>>>;

/// El puerto abierto en la red local.
pub(crate) struct Lan {
    pub(crate) ip: Ipv4Addr,
    pub(crate) base: String,
    pub(crate) subtitles: Subtitles,
    pub(crate) files: Files,
    shutdown: Option<tokio::sync::oneshot::Sender<()>>,
}

impl Drop for Lan {
    fn drop(&mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
    }
}

#[derive(Clone)]
struct LanState {
    state: Arc<State>,
    token: Arc<str>,
    subtitles: Subtitles,
    files: Files,
}

/// Abre el puerto en `ip` (uno libre) dentro del runtime del servidor.
pub(crate) fn open(
    runtime: &tokio::runtime::Handle,
    state: Arc<State>,
    ip: Ipv4Addr,
) -> anyhow::Result<Lan> {
    let listener = std::net::TcpListener::bind(SocketAddr::from((ip, 0)))?;
    listener.set_nonblocking(true)?;
    let port = listener.local_addr()?.port();
    let token = random_token();
    let subtitles: Subtitles = Arc::default();
    let files: Files = Arc::default();
    let lan_state = LanState {
        state,
        token: token.as_str().into(),
        subtitles: subtitles.clone(),
        files: files.clone(),
    };
    let app = Router::new()
        .route("/{token}/sub/{name}", get(subtitle))
        .route("/{token}/file/{index}", get(local_file))
        .route("/{token}/{hash}/{file}", get(stream))
        .route("/{token}/{hash}/{file}/{*name}", get(stream_named))
        .fallback(fallback)
        .layer(middleware::from_fn(cors))
        .with_state(lan_state);
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    runtime.spawn(async move {
        match tokio::net::TcpListener::from_std(listener) {
            Ok(listener) => {
                let result = axum::serve(listener, app)
                    .with_graceful_shutdown(async {
                        let _ = rx.await;
                    })
                    .await;
                if let Err(error) = result {
                    eprintln!("[server] red local: {error}");
                }
            }
            Err(error) => eprintln!("[server] red local: {error}"),
        }
    });
    Ok(Lan {
        ip,
        base: format!("http://{ip}:{port}/{token}/"),
        subtitles,
        files,
        shutdown: Some(tx),
    })
}

/// 128 bits al azar del sistema operativo, en hexadecimal.
fn random_token() -> String {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).expect("no hay fuente de números al azar");
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

async fn cors(request: axum::extract::Request, next: Next) -> Response {
    let preflight = request.method() == Method::OPTIONS;
    let mut response = if preflight {
        StatusCode::NO_CONTENT.into_response()
    } else {
        next.run(request).await
    };
    let headers = response.headers_mut();
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        HeaderValue::from_static("*"),
    );
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_METHODS,
        HeaderValue::from_static("GET, HEAD, OPTIONS"),
    );
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_HEADERS,
        HeaderValue::from_static("Range, Content-Type"),
    );
    headers.insert(
        header::ACCESS_CONTROL_EXPOSE_HEADERS,
        HeaderValue::from_static("Content-Range, Content-Length, Accept-Ranges"),
    );
    response
}

async fn fallback() -> StatusCode {
    StatusCode::NOT_FOUND
}

async fn stream(
    AxumState(lan): AxumState<LanState>,
    Path((token, hash, file)): Path<(String, String, String)>,
    query: RawQuery,
    headers: HeaderMap,
) -> Response {
    if *token != *lan.token {
        return StatusCode::NOT_FOUND.into_response();
    }
    http::stream(AxumState(lan.state), Path((hash, file)), query, headers).await
}

async fn stream_named(
    lan: AxumState<LanState>,
    Path((token, hash, file, _name)): Path<(String, String, String, String)>,
    query: RawQuery,
    headers: HeaderMap,
) -> Response {
    stream(lan, Path((token, hash, file)), query, headers).await
}

async fn local_file(
    AxumState(lan): AxumState<LanState>,
    Path((token, index)): Path<(String, usize)>,
    headers: HeaderMap,
) -> Response {
    if *token != *lan.token {
        return StatusCode::NOT_FOUND.into_response();
    }
    let path = lan.files.lock().unwrap().get(index).cloned();
    match path {
        Some(path) => http::serve_local(&path, &headers).await,
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn subtitle(
    AxumState(lan): AxumState<LanState>,
    Path((token, name)): Path<(String, String)>,
) -> Response {
    if *token != *lan.token {
        return StatusCode::NOT_FOUND.into_response();
    }
    let Some(bytes) = lan.subtitles.lock().unwrap().get(&name).cloned() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    Response::builder()
        .header(header::CONTENT_TYPE, "text/vtt; charset=utf-8")
        .body(Body::from(bytes))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

#[cfg(test)]
mod tests {
    #[test]
    fn tokens_are_random() {
        let (a, b) = (super::random_token(), super::random_token());
        assert_eq!(a.len(), 32);
        assert_ne!(a, b);
    }
}
