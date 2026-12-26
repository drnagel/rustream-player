//! Videos para un navegador: los MKV se pasan a HLS sin recomprimir (ver `rustream-remux`), y
//! el resto se manda tal cual.
//!
//! Cada segmento se arma cuando se pide. Si el navegador corta el pedido (al saltar a otra
//! parte), se deja de leer: si no, quedarían lecturas colgadas esperando datos del torrent.

use std::{
    future::Future,
    io::SeekFrom,
    net::{Ipv4Addr, TcpListener},
    path::PathBuf,
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll},
};

use axum::{
    extract::{Path, RawQuery, State as AxumState},
    http::HeaderMap,
    response::Response,
};
pub use rustream_remux::{Error, Line, Movie, Reason};
use tokio::io::{AsyncRead, AsyncSeek, ReadBuf};
use tokio_util::{
    io::SyncIoBridge,
    sync::{CancellationToken, WaitForCancellationFutureOwned},
};

use crate::{home, http, lan, parse_hash, remote::Remote, Lease, State};
pub use crate::{home::Serving, remote::Link};

/// Videos abiertos que se recuerdan (el índice de cada uno ocupa poco).
const MAX_MOVIES: usize = 8;

/// De dónde sale el video.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    /// Un archivo de un torrent. `query` son los trackers, como en las rutas del servidor.
    Torrent {
        hash: String,
        /// `None`: el más grande.
        file: Option<usize>,
        query: Option<String>,
    },
    File(PathBuf),
    /// Un enlace directo de un complemento.
    Link(Link),
}

type Slot = Arc<tokio::sync::OnceCell<Arc<Movie>>>;
pub(crate) type Movies = Mutex<Vec<(Source, Slot)>>;

/// Una parte de un video: el tipo de contenido y los datos.
pub struct Part {
    pub mime: &'static str,
    pub data: Vec<u8>,
}

const PLAYLIST: &str = "application/vnd.apple.mpegurl";

#[derive(Clone)]
pub struct Hls {
    state: Arc<State>,
    runtime: tokio::runtime::Handle,
}

/// Un puerto propio en la red local para que un Chromecast lea lo que se le manda. Se cierra al
/// soltarlo.
pub struct Share(lan::Lan);

impl Share {
    /// Publica un video y devuelve su dirección.
    pub fn video(&self, source: &Source, mime: &'static str) -> String {
        let mut videos = self.0.videos.lock().unwrap();
        videos.push((source.clone(), mime));
        format!("{}video/{}", self.0.base, videos.len() - 1)
    }

    /// Publica un subtítulo WebVTT y devuelve su dirección.
    pub fn subtitle(&self, vtt: String) -> String {
        let mut subtitles = self.0.subtitles.lock().unwrap();
        let name = format!("{}.vtt", subtitles.len());
        subtitles.insert(name.clone(), vtt.into_bytes());
        format!("{}sub/{name}", self.0.base)
    }
}

trait Input: AsyncRead + AsyncSeek + Send + Unpin {}
impl<T: AsyncRead + AsyncSeek + Send + Unpin> Input for T {}

impl Hls {
    pub(crate) fn new(state: Arc<State>, runtime: tokio::runtime::Handle) -> Self {
        Self { state, runtime }
    }

    /// Atiende `router` en `listener` hasta que se suelte lo que devuelve; ahí se cortan también
    /// las conexiones abiertas. Solo se aceptan equipos de la red local.
    pub fn serve(&self, listener: TcpListener, router: axum::Router) -> std::io::Result<Serving> {
        home::serve(&self.runtime, listener, router)
    }

    /// Abre un puerto en `ip` para mandarle videos a un Chromecast.
    pub fn share(&self, ip: Ipv4Addr) -> std::io::Result<Share> {
        lan::open(&self.runtime, self.state.clone(), ip)
            .map(Share)
            .map_err(|e| std::io::Error::other(format!("{e:#}")))
    }

    /// Dónde está el video en el disco, si está completo.
    pub fn local_path(&self, source: &Source) -> Option<PathBuf> {
        match source {
            Source::File(path) => Some(path.clone()),
            Source::Torrent { hash, file, .. } => {
                let handle = self.state.get(&parse_hash(hash)?)?;
                http::complete_file(&handle, *file)
            }
            Source::Link(_) => None,
        }
    }

    /// La parte ya bajada de un torrent abierto (0 a 1).
    pub fn downloaded(&self, source: &Source) -> Option<f64> {
        let Source::Torrent { hash, file, .. } = source else {
            return None;
        };
        let status = http::status(&*self.state.get(&parse_hash(hash)?)?, *file);
        (status.file_length > 0).then_some(status.file_progress)
    }

    /// Qué trae el video. La primera vez lee el encabezado y el índice, que suele estar al
    /// final: con un torrent recién empezado puede tardar.
    pub async fn movie(&self, source: &Source) -> Result<Arc<Movie>, Error> {
        let slot = {
            let mut movies = self.state.movies.lock().unwrap();
            match movies.iter().position(|(s, _)| s == source) {
                Some(at) => {
                    let entry = movies.remove(at);
                    movies.push(entry);
                }
                None => {
                    if movies.len() >= MAX_MOVIES {
                        movies.remove(0);
                    }
                    movies.push((source.clone(), Slot::default()));
                }
            }
            movies.last().expect("recién agregado").1.clone()
        };
        let open = || async {
            self.read(source, |input| Movie::open(input).map(Arc::new))
                .await
        };
        slot.get_or_try_init(open).await.cloned()
    }

    /// Una parte del video: `master.m3u8`, `media.m3u8`, `init.mp4` o `{número}.m4s`. `None` si
    /// no existe. `query` se repite en las direcciones de la lista.
    pub async fn part(
        &self,
        source: &Source,
        audio: usize,
        name: &str,
        query: Option<&str>,
    ) -> Result<Option<Part>, Error> {
        let movie = self.movie(source).await?;
        let tail = query.map(|q| format!("?{q}")).unwrap_or_default();
        let part = |mime, data| Ok(Some(Part { mime, data }));
        match name {
            "master.m3u8" => {
                let list = movie.master_playlist(audio, &format!("media.m3u8{tail}"));
                part(PLAYLIST, list.into_bytes())
            }
            "media.m3u8" => {
                let init = format!("init.mp4{tail}");
                let list = movie.media_playlist(&init, |n| format!("{n}.m4s{tail}"));
                part(PLAYLIST, list.into_bytes())
            }
            "init.mp4" => part("video/mp4", movie.init(audio)),
            _ => {
                let index = name.strip_suffix(".m4s").and_then(|n| n.parse().ok());
                let Some(index) = index.filter(|n| *n < movie.segment_count()) else {
                    return Ok(None);
                };
                let data = self
                    .read(source, move |input| movie.segment(input, audio, index))
                    .await?;
                Ok(data.map(|data| Part {
                    mime: "video/mp4",
                    data,
                }))
            }
        }
    }

    /// Los subtítulos de una pista que están en un segmento. `None` si no existe.
    pub async fn lines(
        &self,
        source: &Source,
        track: usize,
        segment: usize,
    ) -> Result<Option<Vec<Line>>, Error> {
        let movie = self.movie(source).await?;
        if track >= movie.subtitles.len() || segment >= movie.segment_count() {
            return Ok(None);
        }
        self.read(source, move |input| movie.lines(input, track, segment))
            .await
    }

    /// Si es un MP4, que un navegador abre sin cambiarle nada.
    pub async fn is_mp4(&self, source: &Source) -> Result<bool, Error> {
        let read = |mut input: SyncIoBridge<Cancellable>| {
            let mut start = [0; 8];
            std::io::Read::read_exact(&mut input, &mut start)?;
            Ok(&start[4..] == b"ftyp")
        };
        self.read(source, read).await
    }

    /// El archivo tal cual, con soporte de rangos (un MP4).
    pub async fn direct(&self, source: &Source, headers: HeaderMap) -> Response {
        match source {
            Source::File(path) => http::serve_local(path, &headers).await,
            Source::Torrent { hash, file, query } => {
                let file = file.map_or("-1".into(), |file| file.to_string());
                let path = Path((hash.clone(), file));
                let state = AxumState(self.state.clone());
                http::stream(state, path, RawQuery(query.clone()), headers).await
            }
            Source::Link(link) => link.forward(&headers).await,
        }
    }

    /// Corre `work` (que bloquea) en otro hilo, con el video abierto. Si se deja de esperar el
    /// resultado, la lectura se corta.
    async fn read<T: Send + 'static>(
        &self,
        source: &Source,
        work: impl FnOnce(SyncIoBridge<Cancellable>) -> Result<T, Error> + Send + 'static,
    ) -> Result<T, Error> {
        let other = |e: String| Error::Io(std::io::Error::other(e));
        let (input, lease): (Box<dyn Input>, Option<Lease>) = match source {
            Source::File(path) => (Box::new(tokio::fs::File::open(path).await?), None),
            Source::Link(link) => (Box::new(Remote::open(link.clone()).await?), None),
            Source::Torrent { hash, file, query } => {
                let hash = parse_hash(hash).ok_or_else(|| other("invalid infoHash".into()))?;
                let (trackers, must_include) = http::query_params(query.clone());
                let (handle, file, lease) = self
                    .state
                    .open(hash, *file, trackers, &must_include)
                    .await
                    .map_err(|e| other(format!("{e:#}")))?;
                let stream = handle.stream(file).await;
                let stream = stream.map_err(|e| other(format!("{e:#}")))?;
                (Box::new(stream), Some(lease))
            }
        };
        let cancel = CancellationToken::new();
        let cancelled = Box::pin(cancel.clone().cancelled_owned());
        let _guard = cancel.drop_guard();
        let runtime = tokio::runtime::Handle::current();
        let task = tokio::task::spawn_blocking(move || {
            let _lease = lease;
            work(SyncIoBridge::new_with_handle(
                Cancellable { input, cancelled },
                runtime,
            ))
        });
        task.await.map_err(|e| other(e.to_string()))?
    }
}

/// Una lectura que se puede cortar mientras espera datos.
struct Cancellable {
    input: Box<dyn Input>,
    cancelled: Pin<Box<WaitForCancellationFutureOwned>>,
}

impl Cancellable {
    fn check(&mut self, cx: &mut Context<'_>) -> std::io::Result<()> {
        match self.cancelled.as_mut().poll(cx) {
            Poll::Ready(()) => Err(std::io::Error::other("the request was cancelled")),
            Poll::Pending => Ok(()),
        }
    }
}

impl AsyncRead for Cancellable {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        self.check(cx)?;
        Pin::new(&mut self.input).poll_read(cx, buf)
    }
}

impl AsyncSeek for Cancellable {
    fn start_seek(mut self: Pin<&mut Self>, position: SeekFrom) -> std::io::Result<()> {
        Pin::new(&mut self.input).start_seek(position)
    }

    fn poll_complete(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<u64>> {
        self.check(cx)?;
        Pin::new(&mut self.input).poll_complete(cx)
    }
}
