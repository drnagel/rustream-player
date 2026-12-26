//! Ver Rustream desde el navegador de otro equipo de la casa (Safari en un iPad, por ejemplo).
//!
//! Está apagado hasta que se activa en Ajustes. Al activarlo se abre un puerto en la red local
//! con una página web; se entra con un PIN o con el código QR, que lo lleva adentro.

use std::cell::RefCell;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use axum::extract::{DefaultBodyLimit, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use rustream_server::hls::{Hls, Serving};
use serde_json::{json, Value};
use slint::{ComponentHandle, Image, Rgb8Pixel, SharedPixelBuffer, Timer, TimerMode};

use crate::awake::Awake;
use crate::i18n::{tr, trf};
use crate::web_api::{self, Api};
use crate::web_auth::{Access, Denied};
use crate::{bridge, cast, settings_page, AppWindow, WebAccess};

/// Siempre el mismo, así sirve guardar la página. Si está ocupado se usa uno libre.
const PORT: u16 = 11580;
const COOKIE: &str = "rustream";
/// Cuánto dura la sesión de un equipo: 90 días.
const COOKIE_SECONDS: u32 = 90 * 24 * 60 * 60;

type Shared = Arc<Mutex<Access>>;

struct Web {
    hls: Option<Hls>,
    access: Shared,
    serving: Option<(Serving, u16)>,
    data_dir: PathBuf,
    /// Lo que ve la página; existe mientras el puerto está abierto.
    api: Option<Arc<Api>>,
    /// Mientras se mira algo desde otro dispositivo, la computadora no se duerme.
    awake: Option<Awake>,
    /// La dirección que se muestra: cambia si la computadora pasa a otra red.
    ip: Option<Ipv4Addr>,
}

thread_local! {
    static WEB: RefCell<Option<Web>> = const { RefCell::new(None) };
    static TIMER: Timer = Timer::default();
}

fn lock(access: &Shared) -> MutexGuard<'_, Access> {
    access.lock().unwrap_or_else(|e| e.into_inner())
}

fn with<T>(f: impl FnOnce(&mut Web) -> T) -> Option<T> {
    WEB.with(|web| web.borrow_mut().as_mut().map(f))
}

/// Prepara la opción de Ajustes y, si había quedado activada, abre el puerto.
pub fn init(app: &AppWindow, hls: Option<Hls>, data_dir: &Path) {
    let access = Arc::new(Mutex::new(Access::load(data_dir)));
    let enabled = lock(&access).enabled();
    let web = Web {
        hls,
        access,
        serving: None,
        data_dir: data_dir.to_path_buf(),
        api: None,
        awake: None,
        ip: None,
    };
    WEB.with(|slot| *slot.borrow_mut() = Some(web));
    let state = app.global::<WebAccess>();
    state.set_windows(cfg!(windows));
    state.on_toggle({
        let weak = app.as_weak();
        move |on| {
            if let Some(app) = weak.upgrade() {
                toggle(&app, on);
            }
        }
    });
    state.on_renew_pin({
        let weak = app.as_weak();
        move || {
            let Some(app) = weak.upgrade() else { return };
            let result = with(|web| lock(&web.access).renew());
            report(&app, result.transpose().map(|_| ()));
            show(&app);
        }
    });
    if enabled {
        if let Err(error) = open() {
            eprintln!("[web] no se pudo abrir el puerto: {error}");
            settings_page::status(app, "web", &failed(&error), true);
        }
        show(app);
    }
}

fn failed(error: &std::io::Error) -> String {
    trf("Couldn't turn it on: {}", &[error])
}

fn report(app: &AppWindow, result: std::io::Result<()>) {
    let (message, error) = match result {
        Ok(()) => (String::new(), false),
        Err(e) => (trf("Couldn't save the setting: {}", &[&e]), true),
    };
    settings_page::status(app, "web", &message, error);
}

fn toggle(app: &AppWindow, on: bool) {
    if on {
        if let Err(error) = open() {
            settings_page::status(app, "web", &failed(&error), true);
            return show(app);
        }
    } else {
        // Al soltarlo se cierran el puerto y los videos que se estén mirando.
        with(|web| {
            web.serving = None;
            web.awake = None;
            if let Some(api) = web.api.take() {
                api.close();
            }
        });
    }
    let saved = with(|web| lock(&web.access).set_enabled(on));
    report(app, saved.transpose().map(|_| ()));
    show(app);
}

fn open() -> std::io::Result<()> {
    with(|web| {
        if web.serving.is_some() {
            return Ok(());
        }
        let Some(hls) = &web.hls else {
            return Err(std::io::Error::other(tr(
                "the torrent server isn't running",
            )));
        };
        let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, PORT))
            .or_else(|_| TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)))?;
        let port = listener.local_addr()?.port();
        let runtime = bridge::with(|b| b.runtime().clone());
        let api = runtime.map(|runtime| Api::new(runtime, hls.clone(), web.data_dir.clone()));
        let content = api.clone().map(web_api::router).unwrap_or_default();
        let serving = hls.serve(listener, router(web.access.clone(), content))?;
        web.serving = Some((serving, port));
        web.api = api;
        Ok(())
    })
    .unwrap_or(Ok(()))
}

/// Pone en Ajustes la dirección, el PIN y el código QR.
fn show(app: &AppWindow) {
    let state = app.global::<WebAccess>();
    let shown = with(|web| {
        web.ip = local_ip();
        let port = web.serving.as_ref()?.1;
        let url = web.ip.map(|ip| format!("http://{ip}:{port}/"));
        Some((url, lock(&web.access).pin().to_string()))
    });
    let Some(Some((url, pin))) = shown else {
        state.set_on(false);
        return TIMER.with(Timer::stop);
    };
    // El PIN va después del `#`, que el navegador no manda por la red.
    let code = url.as_ref().and_then(|url| qr(&format!("{url}#{pin}")));
    state.set_code(code.unwrap_or_default());
    state.set_address(url.unwrap_or_default().into());
    state.set_pin(format!("{} {}", &pin[..3], &pin[3..]).into());
    state.set_on(true);
    let weak = app.as_weak();
    TIMER.with(|timer| {
        timer.start(TimerMode::Repeated, Duration::from_secs(10), move || {
            let changed = with(|web| {
                let in_use = web.api.as_ref().is_some_and(|api| api.in_use());
                if !in_use {
                    web.awake = None;
                } else if web.awake.is_none() {
                    web.awake = Awake::computer_only();
                }
                web.ip != local_ip()
            });
            let changed = changed.unwrap_or(false);
            if let Some(app) = weak.upgrade().filter(|_| changed) {
                show(&app);
            }
        });
    });
}

/// La dirección de esta computadora en la red de la casa.
fn local_ip() -> Option<Ipv4Addr> {
    // Una dirección reservada para ejemplos: solo sirve para saber por qué red se sale.
    cast::local_ip_for(Ipv4Addr::new(192, 0, 2, 1))
}

/// Un código QR con su margen, un píxel por cuadrito (la interfaz lo agranda).
fn qr(text: &str) -> Option<Image> {
    const MARGIN: i32 = 3;
    let code = qrcodegen::QrCode::encode_text(text, qrcodegen::QrCodeEcc::Medium).ok()?;
    let side = code.size() + 2 * MARGIN;
    let mut pixels = SharedPixelBuffer::<Rgb8Pixel>::new(side as u32, side as u32);
    for (at, pixel) in pixels.make_mut_slice().iter_mut().enumerate() {
        let (x, y) = (at as i32 % side - MARGIN, at as i32 / side - MARGIN);
        // Fuera del código, `get_module` da "claro".
        let value = if code.get_module(x, y) { 0 } else { 255 };
        *pixel = Rgb8Pixel::new(value, value, value);
    }
    Some(Image::from_rgb8(pixels))
}

/// `content` es lo que solo se ve después de entrar con el PIN.
fn router(access: Shared, content: Router) -> Router {
    let private = Router::new()
        .route("/api/session", get(|| async { StatusCode::NO_CONTENT }))
        .route("/api/leave", post(leave))
        .with_state(access.clone())
        .merge(content)
        .route_layer(middleware::from_fn_with_state(access.clone(), signed_in));
    let asset = |kind: &'static str, text: &'static str| {
        get(move || async move { ([(header::CONTENT_TYPE, kind)], text) })
    };
    Router::new()
        .route(
            "/",
            asset(
                "text/html; charset=utf-8",
                include_str!("../web/index.html"),
            ),
        )
        .route(
            "/app.js",
            asset(
                "text/javascript; charset=utf-8",
                include_str!("../web/app.js"),
            ),
        )
        .route(
            "/style.css",
            asset("text/css; charset=utf-8", include_str!("../web/style.css")),
        )
        .route("/api/enter", post(enter))
        .with_state(access)
        .merge(private)
        .layer(DefaultBodyLimit::max(16 * 1024))
        .layer(middleware::from_fn(guard))
}

/// Reglas para todas las respuestas, y rechazo de lo que venga de otra página.
async fn guard(request: Request, next: Next) -> Response {
    if !trusted(request.headers()) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    for (name, value) in [
        (
            header::CONTENT_SECURITY_POLICY,
            "default-src 'self'; img-src 'self' https: http: data:; media-src 'self' blob:; \
             frame-ancestors 'none'; base-uri 'none'; form-action 'none'",
        ),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::REFERRER_POLICY, "no-referrer"),
        (header::CACHE_CONTROL, "no-store"),
    ] {
        headers
            .entry(name)
            .or_insert(HeaderValue::from_static(value));
    }
    response
}

/// Se entra siempre por la dirección IP: con un nombre, otra página podría hacerse pasar por esta
/// (cambiando a dónde apunta su nombre). Y si el pedido dice de qué página viene, es esta misma.
fn trusted(headers: &HeaderMap) -> bool {
    let text = |name| {
        headers
            .get(name)
            .and_then(|v: &HeaderValue| v.to_str().ok())
    };
    let Some(host) = text(header::HOST) else {
        return false;
    };
    let by_ip = host.parse::<SocketAddr>().is_ok() || host.parse::<IpAddr>().is_ok();
    let origin = headers
        .contains_key(header::ORIGIN)
        .then(|| text(header::ORIGIN));
    by_ip && origin.is_none_or(|origin| origin == Some(&format!("http://{host}")))
}

/// La clave de la sesión, de la cookie.
fn session(headers: &HeaderMap) -> Option<&str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(name, _)| *name == COOKIE)
        .map(|(_, key)| key)
}

async fn signed_in(State(access): State<Shared>, request: Request, next: Next) -> Response {
    let open = session(request.headers()).is_some_and(|key| lock(&access).is_open(key));
    if !open {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    next.run(request).await
}

fn cookie(key: &str, seconds: u32) -> [(header::HeaderName, String); 1] {
    let value = format!("{COOKIE}={key}; Path=/; Max-Age={seconds}; HttpOnly; SameSite=Strict");
    [(header::SET_COOKIE, value)]
}

async fn enter(State(access): State<Shared>, Json(body): Json<Value>) -> Response {
    let pin = body["pin"].as_str().unwrap_or_default();
    let result = lock(&access).enter(pin, Instant::now());
    match result {
        Ok(key) => (StatusCode::NO_CONTENT, cookie(&key, COOKIE_SECONDS)).into_response(),
        Err(Denied::Wrong) => (StatusCode::FORBIDDEN, Json(json!({}))).into_response(),
        Err(Denied::Wait(left)) => {
            let wait = left.as_secs_f64().ceil() as u64;
            (StatusCode::TOO_MANY_REQUESTS, Json(json!({ "wait": wait }))).into_response()
        }
    }
}

async fn leave(State(access): State<Shared>, headers: HeaderMap) -> Response {
    if let Some(key) = session(&headers) {
        lock(&access).leave(key);
    }
    (StatusCode::NO_CONTENT, cookie("", 0)).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_trusts_its_own_page() {
        let trusts = |host: &str, origin: Option<&str>| {
            let mut headers = HeaderMap::new();
            headers.insert(header::HOST, host.parse().unwrap());
            if let Some(origin) = origin {
                headers.insert(header::ORIGIN, origin.parse().unwrap());
            }
            trusted(&headers)
        };
        assert!(trusts("192.168.1.5:11580", None));
        assert!(trusts(
            "192.168.1.5:11580",
            Some("http://192.168.1.5:11580")
        ));
        assert!(!trusts("192.168.1.5:11580", Some("http://malo.example")));
        assert!(!trusts("192.168.1.5:11580", Some("null")));
        assert!(!trusts("malo.example:11580", None));
        assert!(!trusted(&HeaderMap::new()));
    }

    #[test]
    fn finds_the_session_cookie() {
        let mut headers = HeaderMap::new();
        assert_eq!(session(&headers), None);
        headers.insert(header::COOKIE, "a=1; rustream=clave; b=2".parse().unwrap());
        assert_eq!(session(&headers), Some("clave"));
    }

    /// El recorrido completo, con pedidos de verdad.
    #[test]
    fn needs_the_pin() {
        let dir = std::env::temp_dir().join(format!("rustream-web-http-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let access = Arc::new(Mutex::new(Access::load(&dir)));
        let pin = lock(&access).pin().to_string();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let secret = Router::new().route("/api/secret", get(|| async { "x" }));
        let app = router(access, secret);
        runtime.block_on(async {
            let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
                .await
                .unwrap();
            let base = format!("http://{}", listener.local_addr().unwrap());
            tokio::spawn(async move { axum::serve(listener, app).await });
            let client = reqwest::Client::new();
            let session = |cookie: String| {
                let request = client.get(format!("{base}/api/session"));
                let request = request.header("cookie", cookie);
                async { request.send().await.unwrap().status().as_u16() }
            };
            let enter = |pin: &str| {
                client
                    .post(format!("{base}/api/enter"))
                    .json(&json!({"pin": pin}))
                    .send()
            };
            let page = client.get(&base).send().await.unwrap();
            assert_eq!(page.status(), 200);
            assert!(page.headers().contains_key("content-security-policy"));
            assert_eq!(session(String::new()).await, 401);
            let secret = client.get(format!("{base}/api/secret")).send().await;
            assert_eq!(secret.unwrap().status(), 401);
            assert_eq!(enter("no").await.unwrap().status(), 403);
            let entered = enter(&pin).await.unwrap();
            assert_eq!(entered.status(), 204);
            let cookie = entered.headers()["set-cookie"]
                .to_str()
                .unwrap()
                .to_string();
            assert!(cookie.contains("HttpOnly") && cookie.contains("SameSite=Strict"));
            let cookie = cookie.split(';').next().unwrap().to_string();
            assert_eq!(session(cookie.clone()).await, 204);
            let leave = client
                .post(format!("{base}/api/leave"))
                .header("cookie", &cookie);
            assert_eq!(leave.send().await.unwrap().status(), 204);
            assert_eq!(session(cookie).await, 401);
            for _ in 0..4 {
                assert_eq!(enter("no").await.unwrap().status(), 403);
            }
            assert_eq!(enter("no").await.unwrap().status(), 429);
            assert_eq!(enter(&pin).await.unwrap().status(), 429);
        });
        std::fs::remove_dir_all(dir).unwrap();
    }
}
