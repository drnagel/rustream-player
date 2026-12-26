//! Envío a Chromecast (protocolo Cast v2) y búsqueda de dispositivos en la red (mDNS).
//!
//! El protocolo es chico: una conexión TLS al puerto 8009 por la que van mensajes protobuf
//! (`CastMessage`, 4 bytes de largo y después el mensaje) con JSON adentro. Se usa el receptor
//! estándar de Google ("Default Media Receiver", `CC1AD845`), que reproduce una URL: el
//! Chromecast la baja por su cuenta. No hay transcodificación, así que el archivo tiene que ser
//! de un formato que el Chromecast entienda (MP4/H.264 siempre; MKV y HEVC según el modelo).
//!
//! Cada transmisión corre en un hilo propio ([`Session`]) que recibe órdenes por un canal y
//! avisa los cambios con [`Event`].

use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream, UdpSocket};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::i18n::{tr, trf};

const SENDER: &str = "sender-0";
const RECEIVER: &str = "receiver-0";
const NS_CONNECTION: &str = "urn:x-cast:com.google.cast.tp.connection";
const NS_HEARTBEAT: &str = "urn:x-cast:com.google.cast.tp.heartbeat";
const NS_RECEIVER: &str = "urn:x-cast:com.google.cast.receiver";
const NS_MEDIA: &str = "urn:x-cast:com.google.cast.media";
/// Default Media Receiver de Google.
const MEDIA_APP: &str = "CC1AD845";
/// Cuánto se espera el saludo TLS: por Wi-Fi, o recién despierto, un Chromecast puede tardar.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
/// Cuánto espera cada lectura una vez conectado (mientras tanto no se atienden órdenes).
const READ_TIMEOUT: Duration = Duration::from_millis(200);

/// Un Chromecast (o TV con Google Cast) encontrado en la red.
#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub name: String,
    pub model: String,
    pub ip: Ipv4Addr,
    pub port: u16,
}

/// Busca dispositivos durante `duration` y llama a `found` con cada uno nuevo (en el hilo de
/// la búsqueda). Al terminar llama a `done`.
pub fn discover(
    duration: Duration,
    found: impl Fn(Device) + Send + 'static,
    done: impl FnOnce(Option<String>) + Send + 'static,
) {
    std::thread::spawn(move || {
        let daemon = match mdns_sd::ServiceDaemon::new() {
            Ok(daemon) => daemon,
            Err(e) => return done(Some(trf("couldn't search the network: {}", &[&e]))),
        };
        let receiver = match daemon.browse("_googlecast._tcp.local.") {
            Ok(receiver) => receiver,
            Err(e) => {
                let _ = daemon.shutdown();
                return done(Some(trf("couldn't search the network: {}", &[&e])));
            }
        };
        let deadline = Instant::now() + duration;
        let mut seen: Vec<Device> = Vec::new();
        while let Some(left) = deadline.checked_duration_since(Instant::now()) {
            let Ok(event) = receiver.recv_timeout(left) else {
                break;
            };
            if let mdns_sd::ServiceEvent::ServiceResolved(info) = event {
                // Si anuncia varias, la de la red (no la de loopback).
                let mut addresses: Vec<Ipv4Addr> = info.get_addresses_v4().into_iter().collect();
                addresses.sort_by_key(|ip| ip.is_loopback());
                let Some(&ip) = addresses.first() else {
                    continue;
                };
                let name = info
                    .get_property_val_str("fn")
                    .map(str::to_string)
                    .unwrap_or_else(|| info.fullname.split('.').next().unwrap_or("").to_string());
                let device = Device {
                    name,
                    model: info.get_property_val_str("md").unwrap_or("").to_string(),
                    ip,
                    port: info.port,
                };
                if !seen
                    .iter()
                    .any(|d| d.ip == device.ip && d.port == device.port)
                {
                    seen.push(device.clone());
                    found(device);
                }
            }
        }
        let _ = daemon.stop_browse("_googlecast._tcp.local.");
        let _ = daemon.shutdown();
        done(None);
    });
}

/// La IP de esta computadora en la red por la que se llega a `device` (la que el Chromecast
/// puede usar para pedirle el video).
pub fn local_ip_for(device: Ipv4Addr) -> Option<Ipv4Addr> {
    // Conectar un socket UDP no manda nada: solo elige la interfaz de salida.
    let route = |target: Ipv4Addr| {
        let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
        socket.connect((target, 8009)).ok()?;
        match socket.local_addr().ok()?.ip() {
            IpAddr::V4(ip) if !ip.is_loopback() && !ip.is_unspecified() => Some(ip),
            _ => None,
        }
    };
    // Si el "Chromecast" es esta misma computadora (un receptor de prueba), la IP de la red
    // principal.
    route(device).or_else(|| route(Ipv4Addr::new(192, 0, 2, 1)))
}

/// Lo que se manda a reproducir.
#[derive(Clone, Debug)]
pub struct Media {
    pub url: String,
    pub content_type: String,
    pub title: String,
    pub subtitle: String,
    pub image: Option<String>,
    /// Segundo desde donde empezar.
    pub start: f64,
    /// Subtítulo WebVTT: URL, idioma ("es") y nombre.
    pub text_track: Option<(String, String, String)>,
}

/// Órdenes para la sesión.
#[derive(Debug)]
pub enum Command {
    Play,
    Pause,
    Seek(f64),
    Volume(f64),
    /// Vuelve a cargar el video, desde donde va, con este subtítulo (URL, idioma y nombre).
    AddSubtitle((String, String, String)),
    /// Pasa a otro video (o al mismo, con otro subtítulo) sin cerrar la app del Chromecast.
    /// `play` en `false` lo deja en pausa.
    Load {
        media: Box<Media>,
        play: bool,
    },
    /// Deja de transmitir (cierra la app del Chromecast).
    Stop,
}

/// Avisos de la sesión.
#[derive(Clone, Debug)]
pub enum Event {
    /// Conectado y con la app abierta; ya se mandó el video.
    Loading,
    Status(Status),
    /// El Chromecast no pudo reproducir (formato no compatible, URL inalcanzable…).
    Failed(String),
    /// Se cortó la conexión o alguien más tomó el Chromecast.
    Closed(Option<String>),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub playing: bool,
    pub buffering: bool,
    pub time: f64,
    pub duration: f64,
    pub volume: f64,
    pub muted: bool,
    pub finished: bool,
}

/// Una transmisión en curso. Al soltarla se deja de transmitir.
pub struct Session {
    commands: Sender<Command>,
    pub device: Device,
}

impl Session {
    /// Conecta con `device` en otro hilo y manda `media`. Los avisos llegan a `events` (en
    /// ese hilo).
    pub fn start(device: Device, media: Media, events: impl Fn(Event) + Send + 'static) -> Self {
        let (tx, rx) = mpsc::channel();
        let target = device.clone();
        std::thread::Builder::new()
            .name("rustream-cast".into())
            .spawn(move || {
                let result = run(&target, &media, &rx, &events);
                events(Event::Closed(result.err()));
            })
            .expect("no se pudo crear el hilo de Chromecast");
        Session {
            commands: tx,
            device,
        }
    }

    pub fn send(&self, command: Command) {
        let _ = self.commands.send(command);
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Stop);
    }
}

type Tls = rustls::StreamOwned<rustls::ClientConnection, TcpStream>;

struct Connection {
    tls: Tls,
    buffer: Vec<u8>,
    request_id: u64,
}

/// Un mensaje recibido: origen, namespace y JSON.
struct Message {
    source: String,
    namespace: String,
    payload: Value,
}

impl Connection {
    fn open(device: &Device, handshake: Duration) -> Result<Self, String> {
        let failed = |e: std::io::Error| {
            eprintln!("[cast] {}: {e}", device.name);
            if is_timeout(&e) {
                trf("{} didn't respond in time", &[&device.name])
            } else {
                trf("couldn't connect to {}: {}", &[&device.name, &e])
            }
        };
        let address = SocketAddr::from((device.ip, device.port));
        let mut tcp =
            TcpStream::connect_timeout(&address, Duration::from_secs(5)).map_err(failed)?;
        let _ = tcp.set_nodelay(true);
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let config = rustls::ClientConfig::builder_with_provider(provider.clone())
            .with_safe_default_protocol_versions()
            .map_err(|e| e.to_string())?
            .dangerous()
            // Los Chromecast usan certificados propios, que no firma ninguna autoridad.
            .with_custom_certificate_verifier(Arc::new(AcceptAnyCertificate(provider)))
            .with_no_client_auth();
        let name = rustls::pki_types::ServerName::IpAddress(IpAddr::V4(device.ip).into());
        let mut client =
            rustls::ClientConnection::new(Arc::new(config), name).map_err(|e| e.to_string())?;
        // El saludo se completa acá, con su propia espera: si queda para el primer mensaje, usa
        // la de las lecturas y se corta con cualquier Chromecast que tarde más de 200 ms.
        let deadline = Instant::now() + handshake;
        while client.is_handshaking() {
            let left = deadline
                .checked_duration_since(Instant::now())
                .filter(|left| !left.is_zero())
                .ok_or_else(|| failed(ErrorKind::TimedOut.into()))?;
            tcp.set_read_timeout(Some(left))
                .map_err(|e| e.to_string())?;
            client.complete_io(&mut tcp).map_err(failed)?;
        }
        tcp.set_read_timeout(Some(READ_TIMEOUT))
            .map_err(|e| e.to_string())?;
        Ok(Connection {
            tls: rustls::StreamOwned::new(client, tcp),
            buffer: Vec::new(),
            request_id: 0,
        })
    }

    fn next_id(&mut self) -> u64 {
        self.request_id += 1;
        self.request_id
    }

    fn send(&mut self, destination: &str, namespace: &str, payload: &Value) -> Result<(), String> {
        let frame = encode(SENDER, destination, namespace, &payload.to_string());
        self.tls
            .write_all(&frame)
            .and_then(|()| self.tls.flush())
            .map_err(lost)
    }

    /// Lee lo que haya llegado (espera hasta 200 ms) y devuelve los mensajes completos.
    fn receive(&mut self) -> Result<Vec<Message>, String> {
        let mut chunk = [0u8; 16 * 1024];
        match self.tls.read(&mut chunk) {
            Ok(0) => return Err(tr("the Chromecast closed the connection").into()),
            Ok(n) => self.buffer.extend_from_slice(&chunk[..n]),
            Err(e) if is_timeout(&e) => {}
            Err(e) => return Err(lost(e)),
        }
        let mut messages = Vec::new();
        while self.buffer.len() >= 4 {
            let len = u32::from_be_bytes(self.buffer[..4].try_into().unwrap()) as usize;
            if len > 1 << 20 {
                return Err(tr("invalid message from the Chromecast").into());
            }
            if self.buffer.len() < 4 + len {
                break;
            }
            let frame: Vec<u8> = self.buffer.drain(..4 + len).skip(4).collect();
            if let Some((source, namespace, text)) = decode(&frame) {
                if let Ok(payload) = serde_json::from_str(&text) {
                    messages.push(Message {
                        source,
                        namespace,
                        payload,
                    });
                }
            }
        }
        Ok(messages)
    }
}

/// Se acabó la espera (según el sistema, uno u otro).
fn is_timeout(error: &std::io::Error) -> bool {
    matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut)
}

/// El aviso de que se cortó la conexión. El detalle del sistema es largo y no ayuda a quien
/// mira: queda en el registro.
fn lost(error: std::io::Error) -> String {
    eprintln!("[cast] conexión cortada: {error}");
    tr("the connection to the Chromecast was lost").into()
}

/// La sesión: conectar, abrir la app de medios, mandar el video y después seguir el estado.
fn run(
    device: &Device,
    media: &Media,
    commands: &Receiver<Command>,
    events: &dyn Fn(Event),
) -> Result<(), String> {
    let mut media = media.clone();
    let mut conn = Connection::open(device, HANDSHAKE_TIMEOUT)?;
    // Lo que se pidió mientras conectaba: si se canceló, no se abre nada en la TV.
    while let Ok(command) = commands.try_recv() {
        match command {
            Command::Stop => return Ok(()),
            Command::AddSubtitle(track) => media.text_track = Some(track),
            Command::Load { media: other, .. } => media = *other,
            _ => {}
        }
    }
    conn.send(RECEIVER, NS_CONNECTION, &json!({"type": "CONNECT"}))?;
    let id = conn.next_id();
    conn.send(
        RECEIVER,
        NS_RECEIVER,
        &json!({"type": "LAUNCH", "appId": MEDIA_APP, "requestId": id}),
    )?;

    // Datos de la app abierta en el Chromecast.
    let mut transport: Option<String> = None;
    let mut app_session: Option<String> = None;
    let mut media_session: Option<i64> = None;
    // El video anterior: lo que todavía llegue de ese no cuenta para el nuevo.
    let mut replaced: Option<i64> = None;
    let mut loaded = false;
    // El último pedido de carga: si uno nuevo reemplaza a otro, el viejo se avisa como cancelado.
    let mut last_load = 0;
    let mut last_status = Status::default();
    let mut last_ping = Instant::now();
    let mut last_poll = Instant::now();
    let started = Instant::now();

    loop {
        // Órdenes de la interfaz.
        while let Ok(command) = commands.try_recv() {
            if let Command::Load { media: other, play } = command {
                media = *other;
                if let Some(transport) = &transport {
                    replaced = media_session.take().or(replaced);
                    last_status.time = media.start;
                    last_status.duration = 0.0;
                    last_status.finished = false;
                    last_load = conn.next_id();
                    let request = load_request(&media, last_load, play);
                    conn.send(transport, NS_MEDIA, &request)?;
                    events(Event::Loading);
                }
                continue;
            }
            let (Some(transport), Some(session)) = (transport.clone(), media_session) else {
                match command {
                    Command::Stop => {
                        // La app ya está abierta aunque el video no haya empezado.
                        if let Some(app) = &app_session {
                            let id = conn.next_id();
                            let stop = json!({"type": "STOP", "sessionId": app, "requestId": id});
                            let _ = conn.send(RECEIVER, NS_RECEIVER, &stop);
                        }
                        return Ok(());
                    }
                    // Todavía no se mandó el video, o el Chromecast no contestó: si ya se mandó,
                    // se manda otra vez con el subtítulo.
                    Command::AddSubtitle(track) => {
                        media.text_track = Some(track);
                        if let Some(transport) = &transport {
                            last_load = conn.next_id();
                            let request = load_request(&media, last_load, true);
                            conn.send(transport, NS_MEDIA, &request)?;
                        }
                    }
                    _ => {}
                }
                continue;
            };
            let id = conn.next_id();
            match command {
                Command::Play => conn.send(
                    &transport,
                    NS_MEDIA,
                    &json!({"type": "PLAY", "mediaSessionId": session, "requestId": id}),
                )?,
                Command::Pause => conn.send(
                    &transport,
                    NS_MEDIA,
                    &json!({"type": "PAUSE", "mediaSessionId": session, "requestId": id}),
                )?,
                Command::Seek(time) => conn.send(
                    &transport,
                    NS_MEDIA,
                    &json!({"type": "SEEK", "mediaSessionId": session, "currentTime": time, "requestId": id}),
                )?,
                Command::AddSubtitle(track) => {
                    media.text_track = Some(track);
                    if last_status.time > 0.0 {
                        media.start = last_status.time;
                    }
                    last_load = id;
                    let request = load_request(&media, id, last_status.playing);
                    conn.send(&transport, NS_MEDIA, &request)?;
                }
                Command::Volume(level) => conn.send(
                    RECEIVER,
                    NS_RECEIVER,
                    &json!({"type": "SET_VOLUME", "volume": {"level": level.clamp(0.0, 1.0)}, "requestId": id}),
                )?,
                Command::Stop => {
                    if let Some(app) = &app_session {
                        let _ = conn.send(
                            RECEIVER,
                            NS_RECEIVER,
                            &json!({"type": "STOP", "sessionId": app, "requestId": id}),
                        );
                    }
                    return Ok(());
                }
                Command::Load { .. } => {}
            }
        }

        // Latidos: el Chromecast corta si no le llegan.
        if last_ping.elapsed() >= Duration::from_secs(5) {
            last_ping = Instant::now();
            conn.send(RECEIVER, NS_HEARTBEAT, &json!({"type": "PING"}))?;
        }
        if let (Some(transport), Some(session)) = (&transport, media_session) {
            if last_poll.elapsed() >= Duration::from_secs(1) {
                last_poll = Instant::now();
                let id = conn.next_id();
                let request =
                    json!({"type": "GET_STATUS", "mediaSessionId": session, "requestId": id});
                conn.send(&transport.clone(), NS_MEDIA, &request)?;
            }
        }
        if !loaded && started.elapsed() > Duration::from_secs(25) {
            return Err(trf("{} didn't respond in time", &[&device.name]));
        }

        for message in conn.receive()? {
            let kind = message.payload["type"].as_str().unwrap_or("");
            match (message.namespace.as_str(), kind) {
                (NS_HEARTBEAT, "PING") => {
                    conn.send(&message.source, NS_HEARTBEAT, &json!({"type": "PONG"}))?;
                }
                (NS_CONNECTION, "CLOSE") => {
                    if transport.as_deref() == Some(message.source.as_str())
                        || message.source == RECEIVER
                    {
                        return Err(tr("the Chromecast ended the session").into());
                    }
                }
                (NS_RECEIVER, "RECEIVER_STATUS") => {
                    let status = &message.payload["status"];
                    let app = status["applications"]
                        .as_array()
                        .and_then(|apps| apps.iter().find(|a| a["appId"] == MEDIA_APP));
                    if let Some(volume) = status["volume"]["level"].as_f64() {
                        last_status.volume = volume;
                        last_status.muted = status["volume"]["muted"].as_bool().unwrap_or(false);
                    }
                    match app {
                        Some(app) if transport.is_none() => {
                            let id = app["transportId"].as_str().unwrap_or("").to_string();
                            app_session = app["sessionId"].as_str().map(str::to_string);
                            conn.send(&id, NS_CONNECTION, &json!({"type": "CONNECT"}))?;
                            last_load = conn.next_id();
                            let request = load_request(&media, last_load, true);
                            conn.send(&id, NS_MEDIA, &request)?;
                            transport = Some(id);
                            events(Event::Loading);
                        }
                        // Otra app (u otro dispositivo) tomó el Chromecast.
                        None if loaded => {
                            return Err(tr("the Chromecast switched to another app").into());
                        }
                        _ => {}
                    }
                }
                (NS_RECEIVER, "LAUNCH_ERROR") => {
                    let reason = message.payload["reason"].as_str().unwrap_or("?");
                    return Err(trf("couldn't open the player ({})", &[&reason]));
                }
                (NS_MEDIA, "MEDIA_STATUS") => {
                    let Some(entry) = message.payload["status"].as_array().and_then(|s| s.first())
                    else {
                        continue;
                    };
                    let id = entry["mediaSessionId"].as_i64();
                    if id.is_some() && id == replaced {
                        continue;
                    }
                    if let Some(id) = id {
                        media_session = Some(id);
                        loaded = true;
                    }
                    let state = entry["playerState"].as_str().unwrap_or("");
                    let idle_reason = entry["idleReason"].as_str().unwrap_or("");
                    let mut status = last_status.clone();
                    status.playing = state == "PLAYING" || state == "BUFFERING";
                    status.buffering = state == "BUFFERING";
                    if let Some(time) = entry["currentTime"].as_f64() {
                        status.time = time;
                    }
                    if let Some(duration) = entry["media"]["duration"].as_f64() {
                        status.duration = duration;
                    }
                    if let Some(volume) = entry["volume"]["level"].as_f64() {
                        status.volume = volume;
                        status.muted = entry["volume"]["muted"].as_bool().unwrap_or(false);
                    }
                    if state == "IDLE" && idle_reason == "ERROR" {
                        events(Event::Failed(
                            tr("the Chromecast couldn't play this file").into(),
                        ));
                    }
                    status.finished = state == "IDLE" && idle_reason == "FINISHED";
                    if status != last_status {
                        last_status = status.clone();
                        events(Event::Status(status));
                    }
                }
                (NS_MEDIA, "LOAD_CANCELLED")
                    if message.payload["requestId"].as_u64() != Some(last_load) => {}
                (NS_MEDIA, "LOAD_FAILED") | (NS_MEDIA, "LOAD_CANCELLED") => {
                    events(Event::Failed(
                        tr("the Chromecast couldn't open the video: it may be a format it can't play (for example HEVC, or MKV on older models) or it can't reach this computer").into(),
                    ));
                }
                (NS_MEDIA, "INVALID_REQUEST") => {
                    let reason = message.payload["reason"].as_str().unwrap_or("");
                    eprintln!("[cast] pedido inválido: {reason}");
                }
                _ => {}
            }
        }
    }
}

fn load_request(media: &Media, id: u64, autoplay: bool) -> Value {
    let mut metadata = json!({
        "metadataType": 0,
        "title": media.title,
        "subtitle": media.subtitle,
    });
    if let Some(image) = &media.image {
        metadata["images"] = json!([{"url": image}]);
    }
    let mut info = json!({
        "contentId": media.url,
        "streamType": "BUFFERED",
        "contentType": media.content_type,
        "metadata": metadata,
    });
    let mut request = json!({
        "type": "LOAD",
        "requestId": id,
        "media": info.clone(),
        "autoplay": autoplay,
        "currentTime": media.start,
    });
    if let Some((url, language, name)) = &media.text_track {
        info["tracks"] = json!([{
            "trackId": 1,
            "type": "TEXT",
            "subtype": "SUBTITLES",
            "trackContentId": url,
            "trackContentType": "text/vtt",
            "language": language,
            "name": name,
        }]);
        info["textTrackStyle"] = json!({
            "backgroundColor": "#00000000",
            "edgeType": "OUTLINE",
            "edgeColor": "#000000FF",
            "foregroundColor": "#FFFFFFFF",
        });
        request["media"] = info;
        request["activeTrackIds"] = json!([1]);
    }
    request
}

/// Tipo de contenido para el Chromecast, según la extensión del archivo.
pub fn content_type(name: &str) -> &'static str {
    let lower = name.to_ascii_lowercase();
    let path = lower.split(['?', '#']).next().unwrap_or("");
    match path.rsplit('.').next().unwrap_or("") {
        "mkv" => "video/x-matroska",
        "webm" => "video/webm",
        "m3u8" => "application/x-mpegurl",
        "mpd" => "application/dash+xml",
        "mov" => "video/quicktime",
        "ts" => "video/mp2t",
        _ => "video/mp4",
    }
}

/// Lo que tiene el archivo que ese Chromecast probablemente no pueda reproducir (vacío = nada).
/// `video` y `audio` son los nombres de los códecs según mpv. El Chromecast no dice qué soporta,
/// así que es un aviso, no una prohibición.
pub fn warnings(
    model: &str,
    file_name: &str,
    video: Option<&str>,
    audio: Option<&str>,
) -> Vec<&'static str> {
    let model = model.to_ascii_lowercase();
    let mut out = vec![];
    match video {
        None | Some("h264" | "vp8") => {}
        Some("hevc" | "vp9")
            if ["ultra", "google tv", "chromecast hd"]
                .iter()
                .any(|m| model.contains(m)) => {}
        // Un Chromecast con Google TV también puede anunciarse como "Chromecast" a secas, igual
        // que los viejos: el texto tiene que valer para los dos.
        Some("hevc") => out.push(tr(
            "The video is HEVC (H.265). The 4K models and the ones with Google TV can play it; older ones can't.",
        )),
        Some("vp9") => out.push(tr(
            "The video is VP9. Only some Chromecast models can play it.",
        )),
        Some("av1") => out.push(tr("The video is AV1. Only the newest models can play it.")),
        Some(_) => out.push(tr("The video is in a format that Chromecast can't play.")),
    }
    match audio {
        Some("dts") => out.push(tr(
            "The audio is DTS. Chromecast can't play it, so there may be no sound.",
        )),
        Some("truehd" | "mlp") => out.push(tr(
            "The audio is Dolby TrueHD. Chromecast can't play it, so there may be no sound.",
        )),
        _ => {}
    }
    let lower = file_name.to_ascii_lowercase();
    let path = lower.split(['?', '#']).next().unwrap_or("");
    match path.rsplit_once('.').map_or("", |(_, extension)| extension) {
        // Los modelos de las primeras generaciones se anuncian como "Chromecast" a secas.
        "mkv" if model == "chromecast" => out.push(tr(
            "It's an MKV file. Older Chromecast models may not open it.",
        )),
        "avi" | "wmv" | "flv" | "mpg" | "mpeg" | "m2ts" => {
            out.push(tr("Chromecast can't open this type of file."))
        }
        _ => {}
    }
    out
}

/// Convierte un subtítulo SRT (o WebVTT) a WebVTT, que es lo que acepta el Chromecast.
pub fn to_vtt(text: &str) -> String {
    let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    if text.trim_start().starts_with("WEBVTT") {
        return text;
    }
    let mut out = String::from("WEBVTT\n\n");
    for line in text.lines() {
        if line.contains("-->") {
            // 00:01:02,345 --> 00:01:04,000  →  00:01:02.345 --> 00:01:04.000
            out.push_str(&line.replace(',', "."));
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }
    out
}

// --- protobuf mínimo de CastMessage ---------------------------------------------------------
//
// message CastMessage {
//   required ProtocolVersion protocol_version = 1;  // CASTV2_1_0 = 0
//   required string source_id = 2;
//   required string destination_id = 3;
//   required string namespace = 4;
//   required PayloadType payload_type = 5;           // STRING = 0
//   optional string payload_utf8 = 6;
//   optional bytes payload_binary = 7;
// }

fn encode(source: &str, destination: &str, namespace: &str, payload: &str) -> Vec<u8> {
    let mut message = vec![0x08, 0x00];
    for (field, text) in [(2u8, source), (3, destination), (4, namespace)] {
        put_string(&mut message, field, text);
    }
    message.extend_from_slice(&[0x28, 0x00]);
    put_string(&mut message, 6, payload);
    let mut frame = (message.len() as u32).to_be_bytes().to_vec();
    frame.extend(message);
    frame
}

fn put_string(out: &mut Vec<u8>, field: u8, text: &str) {
    out.push((field << 3) | 2);
    put_varint(out, text.len() as u64);
    out.extend_from_slice(text.as_bytes());
}

fn put_varint(out: &mut Vec<u8>, mut value: u64) {
    loop {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        if value == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

fn get_varint(data: &[u8], pos: &mut usize) -> Option<u64> {
    let mut value = 0u64;
    for shift in (0..64).step_by(7) {
        let byte = *data.get(*pos)?;
        *pos += 1;
        value |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Some(value);
        }
    }
    None
}

/// Origen, namespace y texto de un CastMessage (los binarios se ignoran).
fn decode(data: &[u8]) -> Option<(String, String, String)> {
    let (mut source, mut namespace, mut payload) = (String::new(), String::new(), None);
    let mut pos = 0;
    while pos < data.len() {
        let key = get_varint(data, &mut pos)?;
        match key & 7 {
            0 => {
                get_varint(data, &mut pos)?;
            }
            2 => {
                let len = get_varint(data, &mut pos)? as usize;
                let bytes = data.get(pos..pos + len)?;
                pos += len;
                let text = || String::from_utf8_lossy(bytes).into_owned();
                match key >> 3 {
                    2 => source = text(),
                    4 => namespace = text(),
                    6 => payload = Some(text()),
                    _ => {}
                }
            }
            _ => return None,
        }
    }
    Some((source, namespace, payload?))
}

/// Acepta cualquier certificado: los de los Chromecast no se pueden verificar (no los firma una
/// autoridad conocida, y algunos son X.509 v1, que webpki ni siquiera lee). Como la identidad no
/// se verifica, revisar la firma del handshake no agregaría seguridad.
#[derive(Debug)]
struct AcceptAnyCertificate(Arc<rustls::crypto::CryptoProvider>);

impl rustls::client::danger::ServerCertVerifier for AcceptAnyCertificate {
    fn verify_server_cert(
        &self,
        _end_entity: &rustls::pki_types::CertificateDer<'_>,
        _intermediates: &[rustls::pki_types::CertificateDer<'_>],
        _server_name: &rustls::pki_types::ServerName<'_>,
        _ocsp_response: &[u8],
        _now: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &rustls::pki_types::CertificateDer<'_>,
        _dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        Ok(rustls::client::danger::HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _cert: &rustls::pki_types::CertificateDer<'_>,
        _dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        Ok(rustls::client::danger::HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Busca Chromecast reales en la red: `cargo test -p rustream-app finds_devices -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn finds_devices() {
        let (tx, rx) = std::sync::mpsc::channel();
        let found = tx.clone();
        discover(
            Duration::from_secs(5),
            move |d| found.send(Some(d)).unwrap(),
            move |_| tx.send(None).unwrap(),
        );
        while let Ok(Some(device)) = rx.recv() {
            println!("{device:?}");
        }
    }

    #[test]
    fn encodes_and_decodes_messages() {
        let frame = encode(SENDER, RECEIVER, NS_HEARTBEAT, r#"{"type":"PING"}"#);
        let len = u32::from_be_bytes(frame[..4].try_into().unwrap()) as usize;
        assert_eq!(len, frame.len() - 4);
        let (source, namespace, payload) = decode(&frame[4..]).unwrap();
        assert_eq!(source, SENDER);
        assert_eq!(namespace, NS_HEARTBEAT);
        assert_eq!(payload, r#"{"type":"PING"}"#);
        // Un payload de más de 127 bytes usa un largo de dos bytes.
        let long = "x".repeat(300);
        let frame = encode(SENDER, RECEIVER, NS_MEDIA, &long);
        assert_eq!(decode(&frame[4..]).unwrap().2, long);
    }

    #[test]
    fn converts_srt_to_vtt() {
        let srt = "\u{feff}1\r\n00:00:01,500 --> 00:00:03,000\r\nHola, mundo\r\n";
        assert_eq!(
            to_vtt(srt),
            "WEBVTT\n\n1\n00:00:01.500 --> 00:00:03.000\nHola, mundo\n"
        );
        assert_eq!(to_vtt("WEBVTT\n\nx"), "WEBVTT\n\nx");
    }

    #[test]
    fn guesses_content_type() {
        assert_eq!(content_type("Movie.2020.1080p.mkv"), "video/x-matroska");
        assert_eq!(content_type("https://x/a.MP4?token=1"), "video/mp4");
        assert_eq!(content_type("https://x/stream"), "video/mp4");
    }

    /// Un Chromecast que acepta la conexión y no contesta: se espera todo el plazo del saludo,
    /// no los 200 ms de las lecturas (así se cortaba con los que tardaban un poco).
    #[test]
    fn waits_for_a_slow_handshake() {
        let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let device = Device {
            name: "Living".into(),
            model: String::new(),
            ip: Ipv4Addr::LOCALHOST,
            port: listener.local_addr().unwrap().port(),
        };
        let wait = READ_TIMEOUT * 4;
        let started = Instant::now();
        let error = Connection::open(&device, wait).err().unwrap();
        assert!(started.elapsed() >= READ_TIMEOUT * 3, "{error}");
        assert_eq!(error, trf("{} didn't respond in time", &[&"Living"]));
    }

    #[test]
    fn warns_about_formats() {
        let count = |model, file, video, audio| warnings(model, file, Some(video), audio).len();
        assert_eq!(count("Chromecast", "a.mp4", "h264", Some("aac")), 0);
        assert_eq!(count("Chromecast", "a.mkv", "hevc", Some("dts")), 3);
        assert_eq!(count("Chromecast Ultra", "a.mkv", "hevc", Some("eac3")), 0);
        assert_eq!(count("Chromecast HD", "a.mkv", "hevc", Some("eac3")), 0);
        assert_eq!(
            count("Chromecast Ultra", "a.mkv", "h264", Some("truehd")),
            1
        );
        assert_eq!(count("BRAVIA", "http://x/a.avi?b=1", "mpeg4", None), 2);
        assert!(warnings("Chromecast", "http://x/stream", None, None).is_empty());
    }

    #[test]
    fn builds_load_with_subtitles() {
        let media = Media {
            url: "http://192.168.1.5:5000/k/a/1".into(),
            content_type: "video/mp4".into(),
            title: "Sintel".into(),
            subtitle: String::new(),
            image: None,
            start: 12.0,
            text_track: Some(("http://x/sub.vtt".into(), "es".into(), "Español".into())),
        };
        let request = load_request(&media, 3, false);
        assert_eq!(
            request["media"]["tracks"][0]["trackContentType"],
            "text/vtt"
        );
        assert_eq!(request["activeTrackIds"][0], 1);
        assert_eq!(request["currentTime"], 12.0);
        assert_eq!(request["autoplay"], false);
    }
}
