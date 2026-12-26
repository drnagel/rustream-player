//! Página para probar en un navegador los videos que se pasan a HLS.
//!
//! `cargo run -p rustream-server --example web_test -- 0.0.0.0:8080 /carpeta/de/cache video.mkv …`
//! Cada video es un archivo o un torrent (`infoHash/archivo?tr=…`). Solo para pruebas: no pide
//! clave.

use std::{net::TcpListener, sync::Arc};

use axum::{
    extract::{Path, Query, RawQuery, State},
    http::{header, HeaderMap, StatusCode},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use rustream_server::hls::{Hls, Source};
use serde_json::{json, Value};

struct Test {
    hls: Hls,
    videos: Vec<(String, Source)>,
}

type Shared = State<Arc<Test>>;

fn failed(error: impl ToString) -> Response {
    (StatusCode::UNPROCESSABLE_ENTITY, error.to_string()).into_response()
}

async fn list(State(test): Shared) -> Json<Value> {
    let mut out = vec![];
    for (index, (name, source)) in test.videos.iter().enumerate() {
        let direct = name.ends_with(".mp4");
        let audio = match source {
            Source::File(_) if !direct => test.hls.movie(source).await.map_or(1, |m| m.audio.len()),
            _ => 1,
        };
        out.push(
            json!({"name": name, "path": format!("v/{index}/"), "direct": direct, "audio": audio}),
        );
    }
    Json(out.into())
}

#[derive(serde::Deserialize)]
struct Info {
    audio: usize,
}

async fn info(State(test): Shared, Path(index): Path<usize>, Query(info): Query<Info>) -> Response {
    match test.hls.movie(&test.videos[index].1).await {
        Ok(movie) => Json(json!({
            "codecs": movie.codecs(info.audio),
            "durations": movie.durations(),
        }))
        .into_response(),
        Err(error) => failed(error),
    }
}

async fn part(
    State(test): Shared,
    Path((index, audio, name)): Path<(usize, usize, String)>,
    RawQuery(query): RawQuery,
) -> Response {
    let source = &test.videos[index].1;
    let started = std::time::Instant::now();
    match test.hls.part(source, audio, &name, query.as_deref()).await {
        Ok(Some(part)) => {
            println!(
                "{index}/{audio}/{name}: {} KB en {:?}",
                part.data.len() / 1024,
                started.elapsed()
            );
            ([(header::CONTENT_TYPE, part.mime)], part.data).into_response()
        }
        Ok(None) => StatusCode::NOT_FOUND.into_response(),
        Err(error) => {
            println!("{index}/{audio}/{name}: {error}");
            failed(error)
        }
    }
}

async fn direct(State(test): Shared, Path(index): Path<usize>, headers: HeaderMap) -> Response {
    test.hls.direct(&test.videos[index].1, headers).await
}

fn main() -> anyhow::Result<()> {
    // Registro de librqbit con RUST_LOG (por ejemplo, RUST_LOG=librqbit=debug).
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .with_writer(std::io::stderr)
        .init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut config = rustream_server::Config::new((&args[1]).into());
    config.port = 0;
    // Para simular una conexión lenta.
    config.download_limit = std::env::var("RUSTREAM_LIMIT_KBPS")
        .ok()
        .and_then(|s| s.parse::<u32>().ok())
        .map(|kbps| kbps * 1024);
    let server = rustream_server::start(config)?;
    let videos = args[2..].iter().map(|arg| {
        let torrent = arg.split_once('/').filter(|(hash, _)| hash.len() == 40);
        let source = match torrent {
            Some((hash, rest)) => {
                let (file, query) = rest.split_once('?').unwrap_or((rest, ""));
                Source::Torrent {
                    hash: hash.into(),
                    file: file.parse().ok(),
                    query: Some(query.into()),
                }
            }
            None => Source::File(arg.into()),
        };
        let name = match torrent {
            Some((hash, _)) => format!("torrent {}", &hash[..8]),
            None => arg.rsplit('/').next().unwrap_or(arg).to_string(),
        };
        (name, source)
    });
    let test = Arc::new(Test {
        hls: server.hls(),
        videos: videos.collect(),
    });
    let router = Router::new()
        .route("/", get(|| async { Html(include_str!("index.html")) }))
        .route("/videos", get(list))
        .route(
            "/report",
            post(|body: String| async move { println!("INFORME {body}") }),
        )
        .route("/v/{index}/info", get(info))
        .route("/v/{index}/direct", get(direct))
        .route("/v/{index}/{audio}/{name}", get(part))
        .with_state(test);
    let _serving = server.hls().serve(TcpListener::bind(&args[0])?, router)?;
    println!("Escuchando en http://{}/", args[0]);
    loop {
        std::thread::park();
    }
}
