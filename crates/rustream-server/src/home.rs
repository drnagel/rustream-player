//! Un puerto en la red de la casa, para ver Rustream desde un navegador.
//!
//! A diferencia del que usa el Chromecast (`lan.rs`), queda abierto mientras la persona lo tenga
//! activado. Al apagarlo se cortan también los videos que se estén mandando.

use std::{
    future::{Future, IntoFuture},
    io,
    net::{IpAddr, SocketAddr, TcpListener},
    pin::Pin,
    task::{Context, Poll},
    time::Duration,
};

use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    net::TcpStream,
};
use tokio_util::sync::{CancellationToken, DropGuard, WaitForCancellationFutureOwned};

/// Un puerto abierto. Al soltarlo se cierra, con todas sus conexiones.
pub struct Serving {
    _stop: DropGuard,
}

pub(crate) fn serve(
    runtime: &tokio::runtime::Handle,
    listener: TcpListener,
    router: axum::Router,
) -> io::Result<Serving> {
    listener.set_nonblocking(true)?;
    let _context = runtime.enter();
    let stop = CancellationToken::new();
    let home = Home {
        listener: tokio::net::TcpListener::from_std(listener)?,
        stop: stop.clone(),
    };
    let stopped = stop.clone();
    runtime.spawn(async move {
        tokio::select! {
            _ = axum::serve(home, router).into_future() => {}
            () = stopped.cancelled() => {}
        }
    });
    Ok(Serving {
        _stop: stop.drop_guard(),
    })
}

/// Si la dirección es de una red privada (o de esta misma computadora). Con el puerto abierto a
/// internet por error en el router, no se atiende a nadie de afuera.
fn is_home(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(ip) => ip.is_private() || ip.is_loopback() || ip.is_link_local(),
        IpAddr::V6(ip) => ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local(),
    }
}

struct Home {
    listener: tokio::net::TcpListener,
    stop: CancellationToken,
}

impl axum::serve::Listener for Home {
    type Io = Connection;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> (Connection, SocketAddr) {
        loop {
            match self.listener.accept().await {
                Ok((stream, address)) if is_home(address.ip()) => {
                    let _ = stream.set_nodelay(true);
                    let stopped = Box::pin(self.stop.clone().cancelled_owned());
                    return (Connection { stream, stopped }, address);
                }
                Ok(_) => {}
                // Por ejemplo, demasiados archivos abiertos: se espera a que se libere alguno.
                Err(error) => {
                    eprintln!("[server] web: {error}");
                    tokio::time::sleep(Duration::from_millis(500)).await;
                }
            }
        }
    }

    fn local_addr(&self) -> io::Result<SocketAddr> {
        self.listener.local_addr()
    }
}

/// Una conexión que se corta al cerrar el puerto, aunque esté en la mitad de un video.
struct Connection {
    stream: TcpStream,
    stopped: Pin<Box<WaitForCancellationFutureOwned>>,
}

impl Connection {
    fn check(&mut self, cx: &mut Context<'_>) -> io::Result<()> {
        match self.stopped.as_mut().poll(cx) {
            Poll::Ready(()) => {
                // Sin despedida: en Windows, si no, el puerto sigue ocupado hasta que el otro
                // equipo cierre su lado, y no se podría volver a abrir enseguida. En los demás no
                // hace falta, y en macOS a veces el otro lado no se entera del corte.
                #[cfg(windows)]
                let _ = self.stream.set_zero_linger();
                Err(io::ErrorKind::ConnectionAborted.into())
            }
            Poll::Pending => Ok(()),
        }
    }
}

impl AsyncRead for Connection {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        self.check(cx)?;
        Pin::new(&mut self.stream).poll_read(cx, buf)
    }
}

impl AsyncWrite for Connection {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        data: &[u8],
    ) -> Poll<io::Result<usize>> {
        self.check(cx)?;
        Pin::new(&mut self.stream).poll_write(cx, data)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::Ipv4Addr;

    #[test]
    fn only_home_addresses() {
        let home = |ip: &str| is_home(ip.parse().unwrap());
        assert!(home("192.168.1.20") && home("10.0.0.3") && home("172.20.1.1"));
        assert!(home("127.0.0.1") && home("169.254.3.4") && home("::ffff:192.168.1.2"));
        assert!(!home("8.8.8.8") && !home("172.32.0.1") && !home("2001:4860::8888"));
    }

    #[test]
    fn closing_cuts_open_connections() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let address = listener.local_addr().unwrap();
        // Una respuesta que no termina nunca.
        let endless = || async {
            let body = tokio_util::io::ReaderStream::new(tokio::io::repeat(7));
            axum::body::Body::from_stream(body)
        };
        let router = axum::Router::new().route("/", axum::routing::get(endless));
        let serving = serve(runtime.handle(), listener, router).unwrap();
        let mut client = std::net::TcpStream::connect(address).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        client
            .write_all(b"GET / HTTP/1.1\r\nHost: x\r\n\r\n")
            .unwrap();
        let mut data = vec![0; 1 << 16];
        client.read_exact(&mut data).unwrap();
        drop(serving);
        // Quedan los datos que ya estaban en camino, y después se corta.
        let started = std::time::Instant::now();
        loop {
            match client.read(&mut data) {
                Ok(0) => break,
                Ok(_) => assert!(started.elapsed() < Duration::from_secs(4), "sigue mandando"),
                Err(e) => {
                    use io::ErrorKind::{ConnectionAborted, ConnectionReset};
                    let cut = matches!(e.kind(), ConnectionReset | ConnectionAborted);
                    assert!(cut, "{e}");
                    break;
                }
            }
        }
        // Y el puerto queda libre, aunque el otro lado no haya cerrado el suyo.
        while let Err(error) = TcpListener::bind(address) {
            assert!(started.elapsed() < Duration::from_secs(4), "{error}");
            std::thread::sleep(Duration::from_millis(50));
        }
        drop(client);
    }
}
