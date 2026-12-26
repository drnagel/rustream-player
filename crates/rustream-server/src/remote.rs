//! Leer un video de internet (un enlace directo) como si fuera un archivo, con pedidos de rangos.

use std::{
    future::Future,
    io::{self, SeekFrom},
    pin::Pin,
    sync::OnceLock,
    task::{Context, Poll},
    time::Duration,
};

use axum::{
    body::Body,
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use tokio::io::{AsyncRead, AsyncSeek, ReadBuf};

/// Hasta esta distancia, para adelantar se lee y se descarta: pedir de nuevo tarda más.
const SKIP: u64 = 2 << 20;

/// Una dirección y las cabeceras que pide el complemento para abrirla.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Link {
    pub url: String,
    pub headers: Vec<(String, String)>,
}

fn client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(Duration::from_secs(60))
            .build()
            .expect("cliente HTTP")
    })
}

impl Link {
    fn request(&self, range: &str) -> reqwest::RequestBuilder {
        let mut request = client().get(&self.url);
        for (name, value) in &self.headers {
            request = request.header(name, value);
        }
        request.header("Range", range)
    }

    async fn from(self, position: u64) -> io::Result<reqwest::Response> {
        // El error de reqwest trae la dirección, que puede tener una clave.
        let failed = |e: reqwest::Error| io::Error::other(e.without_url().to_string());
        let response = self.request(&format!("bytes={position}-")).send().await;
        let response = response
            .and_then(|r| r.error_for_status())
            .map_err(failed)?;
        if response.status() != reqwest::StatusCode::PARTIAL_CONTENT {
            return Err(io::Error::other("the site doesn't allow seeking"));
        }
        Ok(response)
    }

    /// Repite el pedido del navegador y le pasa la respuesta.
    pub(crate) async fn forward(&self, headers: &HeaderMap) -> Response {
        let range = headers.get(header::RANGE).and_then(|r| r.to_str().ok());
        let answer = match self.request(range.unwrap_or("bytes=0-")).send().await {
            Ok(answer) => answer,
            Err(error) => {
                eprintln!("[server] {}", error.without_url());
                return StatusCode::BAD_GATEWAY.into_response();
            }
        };
        let mut out = HeaderMap::new();
        for name in ["content-length", "content-range", "accept-ranges"] {
            let value = answer.headers().get(name).map(|v| v.as_bytes());
            if let Some(value) = value.and_then(|v| v.try_into().ok()) {
                out.insert(header::HeaderName::from_static(name), value);
            }
        }
        // El tipo del sitio no se usa: una página suya no puede hacerse pasar por la nuestra.
        out.insert(header::CONTENT_TYPE, "video/mp4".parse().expect("válido"));
        let status = StatusCode::from_u16(answer.status().as_u16());
        let status = status.unwrap_or(StatusCode::BAD_GATEWAY);
        (status, out, Body::from_stream(answer.bytes_stream())).into_response()
    }
}

type Opening = Pin<Box<dyn Future<Output = io::Result<reqwest::Response>> + Send>>;
type Data = Pin<Box<dyn AsyncRead + Send>>;

enum Stage {
    Idle,
    Opening(Opening),
    Reading(Data),
}

pub(crate) struct Remote {
    link: Link,
    length: u64,
    position: u64,
    /// Lo que falta descartar para llegar a `position`.
    skip: u64,
    stage: Stage,
}

fn data(response: reqwest::Response) -> Data {
    use futures_util::TryStreamExt;
    let stream = response
        .bytes_stream()
        .map_err(|e| io::Error::other(e.without_url().to_string()));
    Box::pin(tokio_util::io::StreamReader::new(stream))
}

impl Remote {
    pub(crate) async fn open(link: Link) -> io::Result<Self> {
        let response = link.clone().from(0).await?;
        let length = response
            .headers()
            .get("content-range")
            .and_then(|v| v.to_str().ok()?.rsplit('/').next()?.parse().ok())
            .ok_or_else(|| io::Error::other("the site doesn't say the file's size"))?;
        Ok(Self {
            link,
            length,
            position: 0,
            skip: 0,
            stage: Stage::Reading(data(response)),
        })
    }
}

impl AsyncRead for Remote {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = &mut *self;
        if this.position >= this.length || buf.remaining() == 0 {
            return Poll::Ready(Ok(()));
        }
        loop {
            match &mut this.stage {
                Stage::Idle => {
                    this.skip = 0;
                    this.stage = Stage::Opening(Box::pin(this.link.clone().from(this.position)));
                }
                Stage::Opening(opening) => match opening.as_mut().poll(cx) {
                    Poll::Pending => return Poll::Pending,
                    Poll::Ready(Ok(response)) => this.stage = Stage::Reading(data(response)),
                    Poll::Ready(Err(error)) => {
                        this.stage = Stage::Idle;
                        return Poll::Ready(Err(error));
                    }
                },
                Stage::Reading(reader) if this.skip > 0 => {
                    let mut waste = [0u8; 16 * 1024];
                    let wanted = this.skip.min(waste.len() as u64) as usize;
                    let mut waste = ReadBuf::new(&mut waste[..wanted]);
                    match reader.as_mut().poll_read(cx, &mut waste) {
                        Poll::Pending => return Poll::Pending,
                        Poll::Ready(Ok(())) if !waste.filled().is_empty() => {
                            this.skip -= waste.filled().len() as u64;
                        }
                        // Se cortó en el camino: se pide de nuevo desde donde hace falta.
                        Poll::Ready(_) => this.stage = Stage::Idle,
                    }
                }
                Stage::Reading(reader) => {
                    let before = buf.filled().len();
                    let result = reader.as_mut().poll_read(cx, buf);
                    let read = buf.filled().len() - before;
                    this.position += read as u64;
                    return match result {
                        Poll::Ready(Ok(())) if read == 0 => {
                            Poll::Ready(Err(io::ErrorKind::UnexpectedEof.into()))
                        }
                        other => other,
                    };
                }
            }
        }
    }
}

impl AsyncSeek for Remote {
    fn start_seek(mut self: Pin<&mut Self>, position: SeekFrom) -> io::Result<()> {
        let target = match position {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::End(by) => self.length.checked_add_signed(by),
            SeekFrom::Current(by) => self.position.checked_add_signed(by),
        };
        let target = target.ok_or(io::ErrorKind::InvalidInput)?;
        let ahead = target.checked_sub(self.position);
        match (ahead, &self.stage) {
            (Some(0), _) => {}
            (Some(ahead), Stage::Reading(_)) if self.skip + ahead <= SKIP => self.skip += ahead,
            _ => {
                self.stage = Stage::Idle;
                self.skip = 0;
            }
        }
        self.position = target;
        Ok(())
    }

    fn poll_complete(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<u64>> {
        Poll::Ready(Ok(self.position))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };
    use tokio::io::{AsyncReadExt, AsyncSeekExt};

    #[tokio::test]
    async fn reads_and_seeks() {
        let path = std::env::temp_dir().join(format!("rustream-remote-{}", std::process::id()));
        let content: Vec<u8> = (0..6_000_000u32).map(|i| (i * 7 / 3) as u8).collect();
        std::fs::write(&path, &content).unwrap();
        let requests = Arc::new(AtomicUsize::new(0));
        let (file, count) = (path.clone(), requests.clone());
        let serve = move |headers: HeaderMap| async move {
            count.fetch_add(1, Ordering::Relaxed);
            if headers.get("x-key").is_none() {
                return StatusCode::FORBIDDEN.into_response();
            }
            crate::http::serve_local(&file, &headers).await
        };
        let router = axum::Router::new().route("/v", axum::routing::get(serve));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/v?token=secreto", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, router).await });
        let mut link = Link {
            url,
            headers: vec![],
        };
        let error = Remote::open(link.clone()).await.err().unwrap().to_string();
        assert!(
            error.contains("403") && !error.contains("secreto"),
            "{error}"
        );
        link.headers = vec![("x-key".into(), "1".into())];
        let mut remote = Remote::open(link).await.unwrap();
        let mut buffer = vec![0; 1000];
        // Hacia adelante cerca, lejos, hacia atrás y desde el final.
        for (at, expected) in [
            (0, 2),
            (50_000, 2),
            (5_000_000, 3),
            (100, 4),
            (5_999_000, 5),
        ] {
            remote.seek(SeekFrom::Start(at)).await.unwrap();
            remote.read_exact(&mut buffer).await.unwrap();
            assert_eq!(buffer, content[at as usize..at as usize + 1000]);
            assert_eq!(requests.load(Ordering::Relaxed), expected);
        }
        assert_eq!(remote.read(&mut buffer).await.unwrap(), 0);
        assert_eq!(remote.seek(SeekFrom::End(-10)).await.unwrap(), 5_999_990);
        std::fs::remove_file(path).unwrap();
    }
}
