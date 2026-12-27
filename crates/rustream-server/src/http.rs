//! Rutas HTTP del servidor.

use std::{
    future::Future,
    io::SeekFrom,
    pin::Pin,
    sync::Arc,
    task::{Context, Poll},
};

use axum::{
    body::Body,
    extract::{Path, RawQuery, State as AxumState},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use librqbit::{dht::Id20, ManagedTorrent};
use serde_json::{json, Value};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncSeekExt, ReadBuf};

use crate::{files, parse_hash, parts, Lease, Saved, State, StreamSlot, TorrentStatus, VERSION};

type Shared = Arc<State>;

pub(crate) fn router(state: Shared) -> Router {
    Router::new()
        .route("/", get(heartbeat))
        .route("/heartbeat", get(heartbeat))
        .route("/settings", get(settings).post(save_settings))
        .route("/stats.json", get(all_stats))
        .route("/{hash}/stats.json", get(torrent_stats))
        .route("/{hash}/{file}/stats.json", get(file_stats))
        .route("/parts/{hash}/{file}/{name}", get(saved_parts))
        .route("/{hash}/{file}", get(stream))
        .route("/{hash}/{file}/{*name}", get(stream_named))
        .with_state(state)
}

async fn heartbeat() -> Json<Value> {
    Json(json!({ "success": true }))
}

async fn settings(AxumState(state): AxumState<Shared>) -> Json<Value> {
    let base = format!("http://{}", state.addr);
    Json(json!({
        "options": [],
        "values": {
            "serverVersion": VERSION,
            "appPath": "",
            "cacheRoot": state.config.cache_dir,
            "cacheSize": state.cache_limit(),
            "btMaxConnections": 55,
            "btHandshakeTimeout": 20000,
            "btRequestTimeout": 4000,
            "btDownloadSpeedSoftLimit": 0,
            "btDownloadSpeedHardLimit": 0,
            "btMinPeersForStable": 5,
            "remoteHttps": null,
            "localAddonEnabled": false,
            "transcodeProfile": null,
            "proxyStreamsEnabled": false,
        },
        "baseUrl": base,
    }))
}

async fn save_settings() -> Json<Value> {
    // Los ajustes del servidor se manejan desde la app, no por HTTP.
    Json(json!({ "success": true }))
}

/// Parámetros de la URL: `tr` (trackers) y `f` (texto que debe tener el nombre).
pub(crate) fn query_params(query: Option<String>) -> (Vec<String>, Vec<String>) {
    let mut trackers = Vec::new();
    let mut must_include = Vec::new();
    for (key, value) in url::form_urlencoded::parse(query.unwrap_or_default().as_bytes()) {
        match key.as_ref() {
            "tr" => {
                let tracker = value.strip_prefix("tracker:").unwrap_or(&value);
                // Las fuentes "dht:" ya las cubre la DHT de librqbit.
                if !tracker.starts_with("dht:") && tracker.contains("://") {
                    trackers.push(tracker.to_owned());
                }
            }
            "f" => must_include.push(value.into_owned()),
            _ => {}
        }
    }
    (trackers, must_include)
}

fn error(status: StatusCode, message: impl ToString) -> Response {
    (status, message.to_string()).into_response()
}

async fn stream_named(
    state: AxumState<Shared>,
    Path((hash, file, _name)): Path<(String, String, String)>,
    query: RawQuery,
    headers: HeaderMap,
) -> Response {
    stream(state, Path((hash, file)), query, headers).await
}

pub(crate) async fn stream(
    AxumState(state): AxumState<Shared>,
    Path((hash, file)): Path<(String, String)>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> Response {
    let Some(hash) = parse_hash(&hash) else {
        return error(StatusCode::BAD_REQUEST, "invalid infoHash");
    };
    let file = match file.parse::<i64>() {
        Ok(index) if index >= 0 => Some(index as usize),
        Ok(_) => None,
        Err(_) => return error(StatusCode::BAD_REQUEST, "invalid file index"),
    };
    let (trackers, must_include) = query_params(query);
    let (handle, file, lease) = match state.open(hash, file, trackers, &must_include).await {
        Ok(opened) => opened,
        Err(err) if err.is::<crate::space::NoSpace>() => {
            return error(StatusCode::INSUFFICIENT_STORAGE, err)
        }
        Err(err) => return error(StatusCode::NOT_FOUND, format!("{err:#}")),
    };
    match serve_file(&state, hash, handle, file, lease, &headers).await {
        Ok(response) => response,
        Err(response) => response,
    }
}

async fn serve_file(
    state: &Shared,
    hash: Id20,
    handle: Arc<ManagedTorrent>,
    file: usize,
    lease: Lease,
    headers: &HeaderMap,
) -> Result<Response, Response> {
    let name = handle
        .with_metadata(|meta| {
            meta.file_infos[file]
                .relative_filename
                .to_string_lossy()
                .into_owned()
        })
        .unwrap_or_default();
    let reader = handle
        .stream(file)
        .await
        .map_err(|err| error(StatusCode::INTERNAL_SERVER_ERROR, format!("{err:#}")))?;
    let length = reader.len();
    let (status, out, body) = ranged(reader, length, &name, headers).await?;

    let slot = state.register_stream(hash, file);
    let tracked = Tracked::new(body, lease, slot);
    let stream = tokio_util::io::ReaderStream::with_capacity(tracked, 256 * 1024);
    Ok((status, out, Body::from_stream(stream)).into_response())
}

/// Sirve un archivo de esta computadora, con soporte de rangos.
pub(crate) async fn serve_local(path: &std::path::Path, headers: &HeaderMap) -> Response {
    let opened = async {
        let file = tokio::fs::File::open(path).await?;
        let length = file.metadata().await?.len();
        std::io::Result::Ok((file, length))
    };
    let (file, length) = match opened.await {
        Ok(opened) => opened,
        Err(err) => return error(StatusCode::NOT_FOUND, err),
    };
    match ranged(file, length, &path.to_string_lossy(), headers).await {
        Ok((status, out, body)) => {
            let stream = tokio_util::io::ReaderStream::with_capacity(body, 256 * 1024);
            (status, out, Body::from_stream(stream)).into_response()
        }
        Err(response) => response,
    }
}

/// Sirve un archivo completo guardado en partes, sin abrir el torrent.
async fn saved_parts(
    AxumState(state): AxumState<Shared>,
    Path((hash, file, name)): Path<(String, usize, String)>,
    headers: HeaderMap,
) -> Response {
    let Some(hash) = parse_hash(&hash) else {
        return error(StatusCode::BAD_REQUEST, "invalid infoHash");
    };
    let folder = state.config.cache_dir.join(hash.as_string());
    let torrent = tokio::fs::read(folder.join(crate::METADATA_FILE)).await;
    let length = torrent
        .ok()
        .and_then(|bytes| crate::file_length(&bytes, file))
        .filter(|_| parts::dir_of(&folder, file).is_dir());
    let Some(length) = length else {
        return error(StatusCode::NOT_FOUND, "the file isn't in the cache");
    };
    let reader = parts::PartsReader::new(folder, file, length);
    match ranged(reader, length, &name, &headers).await {
        Ok((status, out, body)) => {
            let stream = tokio_util::io::ReaderStream::with_capacity(body, 256 * 1024);
            (status, out, Body::from_stream(stream)).into_response()
        }
        Err(response) => response,
    }
}

type Reader = Box<dyn AsyncRead + Send + Unpin>;

/// Estado, cabeceras y cuerpo de la respuesta para el rango pedido (o el archivo entero).
async fn ranged<R>(
    mut reader: R,
    length: u64,
    name: &str,
    headers: &HeaderMap,
) -> Result<(StatusCode, HeaderMap, Reader), Response>
where
    R: AsyncRead + tokio::io::AsyncSeek + Send + Unpin + 'static,
{
    let mut out = HeaderMap::new();
    out.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    out.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(files::mime_type(name)),
    );

    let range = parse_range(headers, length);
    let (status, body): (StatusCode, Reader) = match range {
        Some(Ok((start, end))) => {
            reader
                .seek(SeekFrom::Start(start))
                .await
                .map_err(|err| error(StatusCode::INTERNAL_SERVER_ERROR, err))?;
            let count = end - start;
            out.insert(header::CONTENT_LENGTH, HeaderValue::from(count));
            out.insert(
                header::CONTENT_RANGE,
                HeaderValue::from_str(&format!("bytes {start}-{}/{length}", end - 1))
                    .expect("cabecera válida"),
            );
            (StatusCode::PARTIAL_CONTENT, Box::new(reader.take(count)))
        }
        Some(Err(())) => {
            out.insert(
                header::CONTENT_RANGE,
                HeaderValue::from_str(&format!("bytes */{length}")).expect("cabecera válida"),
            );
            return Err((StatusCode::RANGE_NOT_SATISFIABLE, out).into_response());
        }
        None => {
            out.insert(header::CONTENT_LENGTH, HeaderValue::from(length));
            (StatusCode::OK, Box::new(reader))
        }
    };
    Ok((status, out, body))
}

/// Lee la cabecera `Range: bytes=inicio-fin`. Devuelve el rango como
/// `[inicio, fin)`, o `Err` si no se puede satisfacer.
fn parse_range(headers: &HeaderMap, length: u64) -> Option<Result<(u64, u64), ()>> {
    let value = headers.get(header::RANGE)?.to_str().ok()?;
    let spec = value.strip_prefix("bytes=")?;
    // Solo el primer rango, si piden varios.
    let spec = spec.split(',').next()?.trim();
    let (start, end) = spec.split_once('-')?;
    let range = if start.is_empty() {
        // Sufijo: los últimos N bytes.
        let suffix = end.parse::<u64>().ok()?;
        if suffix == 0 {
            return Some(Err(()));
        }
        (length.saturating_sub(suffix), length)
    } else {
        let start = start.parse::<u64>().ok()?;
        let end = if end.is_empty() {
            length
        } else {
            end.parse::<u64>().ok()?.saturating_add(1).min(length)
        };
        (start, end)
    };
    if range.0 >= length || range.1 <= range.0 {
        return Some(Err(()));
    }
    Some(Ok(range))
}

/// Envuelve la lectura de un archivo: mantiene el torrent "en uso" mientras dura y se corta
/// si llega una conexión más nueva para el mismo archivo.
struct Tracked<R> {
    inner: R,
    cancelled: Pin<Box<tokio_util::sync::WaitForCancellationFutureOwned>>,
    _slot: StreamSlot,
    _lease: Lease,
}

impl<R> Tracked<R> {
    fn new(inner: R, lease: Lease, slot: StreamSlot) -> Self {
        Self {
            inner,
            cancelled: Box::pin(slot.cancel.clone().cancelled_owned()),
            _slot: slot,
            _lease: lease,
        }
    }
}

impl<R: AsyncRead + Unpin> AsyncRead for Tracked<R> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        if self.cancelled.as_mut().poll(cx).is_ready() {
            return Poll::Ready(Err(std::io::Error::other("replaced by a newer connection")));
        }
        Pin::new(&mut self.inner).poll_read(cx, buf)
    }
}

async fn all_stats(AxumState(state): AxumState<Shared>) -> Json<Value> {
    let handles: Vec<(Id20, Arc<ManagedTorrent>)> = state
        .torrents
        .lock()
        .unwrap()
        .iter()
        .map(|(hash, entry)| (*hash, entry.handle.clone()))
        .collect();
    let map: serde_json::Map<String, Value> = handles
        .into_iter()
        .map(|(hash, handle)| (hash.as_string(), stats_json(&handle, None)))
        .collect();
    Json(Value::Object(map))
}

async fn torrent_stats(AxumState(state): AxumState<Shared>, Path(hash): Path<String>) -> Response {
    let Some(handle) = parse_hash(&hash).and_then(|hash| state.get(&hash)) else {
        return Json(Value::Null).into_response();
    };
    Json(stats_json(&handle, None)).into_response()
}

async fn file_stats(
    AxumState(state): AxumState<Shared>,
    Path((hash, file)): Path<(String, String)>,
) -> Response {
    let Some(handle) = parse_hash(&hash).and_then(|hash| state.get(&hash)) else {
        return Json(Value::Null).into_response();
    };
    let file = file
        .parse::<i64>()
        .ok()
        .and_then(|f| usize::try_from(f).ok());
    let file = file.or_else(|| streaming_file(&handle));
    Json(stats_json(&handle, file)).into_response()
}

/// El archivo que se está bajando: el más grande de los elegidos.
fn streaming_file(handle: &ManagedTorrent) -> Option<usize> {
    let only = handle.only_files().unwrap_or_default();
    handle
        .with_metadata(|meta| {
            only.iter()
                .copied()
                .max_by_key(|index| meta.file_infos.get(*index).map_or(0, |f| f.len))
        })
        .ok()
        .flatten()
}

/// La ruta de un archivo de un torrent, si ya está completo en el disco.
pub(crate) fn complete_file(
    handle: &ManagedTorrent,
    file: Option<usize>,
) -> Option<std::path::PathBuf> {
    let file = file.or_else(|| streaming_file(handle))?;
    let (name, length) = handle
        .with_metadata(|meta| {
            let info = meta.file_infos.get(file)?;
            Some((info.relative_filename.clone(), info.len))
        })
        .ok()
        .flatten()?;
    let done = handle.stats().file_progress.get(file).copied()?;
    let path = handle.output_folder().join(name);
    (done >= length && path.is_file()).then_some(path)
}

/// Como [`complete_file`], también si está guardado en partes.
pub(crate) fn saved(handle: &ManagedTorrent, file: Option<usize>) -> Option<Saved> {
    if let Some(path) = complete_file(handle, file) {
        return Some(Saved::File(path));
    }
    let file = file.or_else(|| streaming_file(handle))?;
    let length = handle
        .with_metadata(|meta| meta.file_infos.get(file).map(|info| info.len))
        .ok()
        .flatten()?;
    let done = handle.stats().file_progress.get(file).copied()?;
    let dir = parts::dir_of(handle.output_folder(), file);
    (done >= length && dir.is_dir()).then_some(Saved::Parts { dir, file })
}

/// Estado resumido de un torrent, para la interfaz.
pub(crate) fn status(handle: &ManagedTorrent, file: Option<usize>) -> TorrentStatus {
    let stats = handle.stats();
    let file = file.or_else(|| streaming_file(handle));
    let (file_name, file_length) = file
        .and_then(|file| {
            handle
                .with_metadata(|meta| {
                    meta.file_infos.get(file).map(|info| {
                        let name = info
                            .relative_filename
                            .file_name()
                            .map(|name| name.to_string_lossy().into_owned());
                        (name, info.len)
                    })
                })
                .ok()
                .flatten()
        })
        .unwrap_or((None, 0));
    let done = file
        .and_then(|file| stats.file_progress.get(file).copied())
        .unwrap_or(0);
    let (peers, download_speed) = stats.live.as_ref().map_or((0, 0.0), |live| {
        (
            live.snapshot.peer_stats.live,
            // librqbit da la velocidad en MiB/s.
            live.download_speed.mbps * 1024.0 * 1024.0,
        )
    });
    TorrentStatus {
        file_name,
        file_length,
        file_progress: if file_length > 0 {
            done as f64 / file_length as f64
        } else {
            0.0
        },
        peers,
        download_speed,
        error: stats.error,
        no_space: None,
    }
}

/// Estadísticas con los nombres de campo del servidor de Stremio.
fn stats_json(handle: &ManagedTorrent, file: Option<usize>) -> Value {
    let stats = handle.stats();
    let files: Vec<Value> = handle
        .with_metadata(|meta| {
            meta.file_infos
                .iter()
                .map(|info| {
                    let path = info.relative_filename.to_string_lossy().into_owned();
                    let name = info
                        .relative_filename
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_else(|| path.clone());
                    json!({
                        "path": path,
                        "name": name,
                        "length": info.len,
                        "offset": info.offset_in_torrent,
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    // librqbit da la velocidad en MiB/s; Stremio la espera en bytes/s.
    let (download_speed, upload_speed, peers, seeders) = match &stats.live {
        Some(live) => (
            live.download_speed.mbps * 1024.0 * 1024.0,
            live.upload_speed.mbps * 1024.0 * 1024.0,
            live.snapshot.peer_stats.live,
            live.snapshot.peer_stats.live_seeders,
        ),
        None => (0.0, 0.0, 0, 0),
    };

    let mut value = json!({
        "infoHash": handle.info_hash().as_string(),
        "name": handle.name(),
        "files": files,
        "downloaded": stats.progress_bytes,
        "uploaded": stats.uploaded_bytes,
        "downloadSpeed": download_speed,
        "uploadSpeed": upload_speed,
        "peers": peers,
        "unchoked": seeders,
        "state": stats.state.to_string(),
        "error": stats.error,
    });

    if let Some(file) = file {
        let length = files
            .get(file)
            .and_then(|f| f["length"].as_u64())
            .unwrap_or(0);
        let done = stats.file_progress.get(file).copied().unwrap_or(0);
        value["streamLen"] = json!(length);
        value["streamName"] = files
            .get(file)
            .map(|f| f["name"].clone())
            .unwrap_or(Value::Null);
        value["streamProgress"] = json!(if length > 0 {
            done as f64 / length as f64
        } else {
            0.0
        });
    }
    value
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(range: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(header::RANGE, HeaderValue::from_str(range).unwrap());
        headers
    }

    #[test]
    fn ranges() {
        assert_eq!(parse_range(&HeaderMap::new(), 100), None);
        assert_eq!(parse_range(&headers("bytes=0-"), 100), Some(Ok((0, 100))));
        assert_eq!(
            parse_range(&headers("bytes=10-19"), 100),
            Some(Ok((10, 20)))
        );
        assert_eq!(
            parse_range(&headers("bytes=90-500"), 100),
            Some(Ok((90, 100)))
        );
        assert_eq!(parse_range(&headers("bytes=-10"), 100), Some(Ok((90, 100))));
        assert_eq!(parse_range(&headers("bytes=100-"), 100), Some(Err(())));
        assert_eq!(
            parse_range(&headers("bytes=0-1,5-9"), 100),
            Some(Ok((0, 2)))
        );
    }

    #[tokio::test]
    async fn serves_local_files() {
        let path = std::env::temp_dir().join(format!("rustream-local-{}.mp4", std::process::id()));
        std::fs::write(&path, b"0123456789").unwrap();
        let response = serve_local(&path, &headers("bytes=2-5")).await;
        assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(response.headers()[header::CONTENT_TYPE], "video/mp4");
        assert_eq!(response.headers()[header::CONTENT_RANGE], "bytes 2-5/10");
        let body = axum::body::to_bytes(response.into_body(), 100)
            .await
            .unwrap();
        assert_eq!(&body[..], b"2345");
        std::fs::remove_file(&path).unwrap();
        let missing = serve_local(&path, &HeaderMap::new()).await;
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);
    }

    #[test]
    fn query() {
        let (trackers, files) = query_params(Some(
            "tr=tracker%3Audp%3A%2F%2Ftracker.example%3A80&tr=dht%3Aabc&f=S01E02".into(),
        ));
        assert_eq!(trackers, vec!["udp://tracker.example:80"]);
        assert_eq!(files, vec!["S01E02"]);
    }
}
