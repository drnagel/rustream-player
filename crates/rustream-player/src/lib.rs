//! Integración con libmpv para dibujar video dentro de la ventana Slint.
//!
//! Usa la render API de libmpv con OpenGL. Slint (renderer femtovg) limpia la ventana,
//! después llama a nuestro notificador `BeforeRendering`, donde mpv dibuja el cuadro
//! actual en el framebuffer, y por último Slint dibuja la interfaz encima. Así los
//! controles quedan superpuestos al video y el código es el mismo en macOS, Windows y Linux.
//!
//! Requisito: la app tiene que usar el renderer `femtovg` (OpenGL); ver [`select_backend`].

use std::cell::RefCell;
use std::ffi::{c_void, CStr, CString};
use std::rc::Rc;

use glow::HasContext;
use libmpv2::render::{OpenGLInitParams, RenderContext, RenderParam, RenderParamApiType};
use libmpv2::Mpv;
use slint::{ComponentHandle, GraphicsAPI, RenderingState, SetRenderingNotifierError};

mod thumbs;
pub use thumbs::Thumbnailer;

/// Versión del crate.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Configura Slint para usar winit con el renderer femtovg (OpenGL), que es el que
/// permite que mpv dibuje en la misma ventana. Llamar antes de crear la primera ventana.
pub fn select_backend() -> Result<(), slint::PlatformError> {
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name("femtovg".into())
        .select()
}

/// Qué quiere decir cada código de error de mpv (`mpv_error`) que puede ver el usuario.
pub const ERROR_TEXTS: &[(i32, &str)] = &[
    (-2, "the player ran out of memory"),
    (-3, "the player isn't ready"),
    (-4, "the player didn't accept this address"),
    (-12, "the player couldn't run the command"),
    (-13, "the player couldn't open the video"),
    (-14, "the player couldn't start the audio"),
    (-15, "the player couldn't start the video output"),
    (-16, "the file has no video or audio"),
    (-17, "the player doesn't know this file format"),
    (-18, "this system can't play the video"),
    (-20, "the player failed"),
];
const UNKNOWN_ERROR: &str = "the player failed";

/// Errores del reproductor.
#[derive(Debug)]
pub enum Error {
    Mpv(libmpv2::Error),
    Notifier(SetRenderingNotifierError),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Mpv(libmpv2::Error::Raw(code)) => {
                let known = ERROR_TEXTS.iter().find(|(c, _)| c == code);
                f.write_str(known.map_or(UNKNOWN_ERROR, |(_, text)| text))
            }
            Error::Mpv(_) => f.write_str(UNKNOWN_ERROR),
            Error::Notifier(e) => write!(f, "couldn't connect the video to the window: {e}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<libmpv2::Error> for Error {
    fn from(e: libmpv2::Error) -> Self {
        Error::Mpv(e)
    }
}

/// Estado de la reproducción, para mostrar en los controles.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Status {
    /// Posición actual en segundos.
    pub position: f64,
    /// Duración total en segundos (0 si todavía no se conoce).
    pub duration: f64,
    /// Si está en pausa.
    pub paused: bool,
    /// Si mpv está esperando datos (cargando o llenando el buffer).
    pub buffering: bool,
    /// Volumen de 0 a 100 (mpv permite hasta 130).
    pub volume: f64,
    pub muted: bool,
    /// Si llegó al final del archivo.
    pub eof: bool,
    /// Velocidad de reproducción (1.0 = normal).
    pub speed: f64,
    /// Si mpv no tiene nada abierto (por ejemplo, porque no pudo abrir el archivo).
    pub idle: bool,
}

/// Tipo de pista de un archivo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackKind {
    Video,
    Audio,
    Subtitle,
}

/// Una pista de audio, video o subtítulos del archivo abierto (o un subtítulo externo agregado).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Track {
    pub id: i64,
    pub kind: TrackKind,
    pub title: Option<String>,
    pub lang: Option<String>,
    pub codec: Option<String>,
    pub selected: bool,
    /// URL o ruta, si es un subtítulo externo.
    pub external: Option<String>,
}

/// Un capítulo del archivo abierto.
#[derive(Debug, Clone, PartialEq)]
pub struct Chapter {
    pub title: String,
    /// Segundo en el que empieza.
    pub start: f64,
}

/// Datos del archivo abierto que sirven para buscar subtítulos.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MediaInfo {
    pub filename: Option<String>,
    pub size: Option<u64>,
}

/// Filtro del modo noche: comprime el volumen (lo que pasa de -34 dB crece 6 veces menos), realza
/// un poco la zona de las voces y limita los picos.
const NIGHT_FILTER: &str = "lavfi=[acompressor=threshold=-34dB:ratio=6:attack=8:release=350:makeup=5,equalizer=f=2500:t=q:w=1:g=3,alimiter=limit=0.8:level=0]";

struct GlState {
    gl: glow::Context,
    render: RenderContext<'static>,
}

struct Inner {
    mpv: &'static Mpv,
    gl: Option<GlState>,
    active: bool,
}

/// Fondo de los subtítulos de texto.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubtitleBackground {
    /// Contorno negro (como mpv por defecto, un poco más grueso).
    Outline,
    /// Contorno fino y sombra.
    Shadow,
    /// Caja negra semitransparente.
    Box,
    /// Caja negra opaca.
    Solid,
}

/// Reproductor de video basado en mpv, dibujado dentro de una ventana Slint.
///
/// Se crea una sola vez y vive toda la vida de la app: para reproducir otra cosa se usa
/// [`Player::load`] sobre la misma instancia.
#[derive(Clone)]
pub struct Player {
    inner: Rc<RefCell<Inner>>,
}

impl Player {
    /// Crea la instancia de mpv (todavía sin ventana).
    pub fn new() -> Result<Self, Error> {
        let mpv = Mpv::with_initializer(|init| {
            init.set_property("vo", "libmpv")?;
            init.set_property("hwdec", "auto-safe")?;
            init.set_property("keep-open", "yes")?;
            init.set_property("idle", "yes")?;
            // Los subtítulos externos pueden venir en cualquier codificación.
            init.set_property("sub-codepage", "auto")?;
            // Un torrent puede tardar en encontrar peers antes de mandar el primer byte.
            init.set_property("network-timeout", 120)?;
            // Memoria intermedia más chica que la de mpv (150 MiB adelante y 50 atrás): los
            // torrents ya quedan en disco y con 64 MiB sobran varios segundos de video en 4K.
            init.set_property("demuxer-max-bytes", "64MiB")?;
            init.set_property("demuxer-max-back-bytes", "16MiB")?;
            // mpv entrega cada cuadro 50 ms antes y `mpv_render_context_render` espera a que llegue
            // su momento: con eso el hilo de la interfaz pasaba más del 90 % del tiempo parado.
            // Sin el adelanto, el cuadro llega en su momento y se dibuja enseguida.
            init.set_property("video-timing-offset", 0.0)?;
            // Los scripts de la ventana propia de mpv, que acá no se usan (cada uno es un hilo con
            // su intérprete de Lua). Según la versión de mpv, alguno puede no existir.
            for script in [
                "load-stats-overlay",
                "load-console",
                "load-osd-console",
                "load-select",
                "load-positioning",
                "load-commands",
                "load-context-menu",
                "load-auto-profiles",
            ] {
                let _ = init.set_property(script, "no");
            }
            // Para depurar: RUSTREAM_MPV_LOG=v muestra el registro de mpv en la terminal.
            if let Ok(level) = std::env::var("RUSTREAM_MPV_LOG") {
                init.set_property("terminal", "yes")?;
                init.set_property("msg-level", format!("all={level}"))?;
            }
            Ok(())
        })?;
        // La instancia de mpv vive toda la vida de la app; la "filtramos" para que el
        // contexto de render (que la referencia) pueda guardarse junto a ella.
        let mpv: &'static Mpv = Box::leak(Box::new(mpv));
        Ok(Self {
            inner: Rc::new(RefCell::new(Inner {
                mpv,
                gl: None,
                active: false,
            })),
        })
    }

    /// Conecta el reproductor a la ventana de `component`: a partir de ahí, mientras esté
    /// activo ([`Player::set_active`]), cada cuadro de video se dibuja debajo de la interfaz.
    pub fn attach<C: ComponentHandle + 'static>(&self, component: &C) -> Result<(), Error> {
        let inner = self.inner.clone();
        let weak = component.as_weak();
        component
            .window()
            .set_rendering_notifier(move |state, api| match state {
                RenderingState::RenderingSetup => {
                    if let Err(e) = setup_gl(&inner, weak.clone(), api) {
                        eprintln!("rustream-player: {e}");
                    }
                }
                RenderingState::BeforeRendering => {
                    let inner = inner.borrow();
                    let (Some(gl), Some(component)) = (inner.gl.as_ref(), weak.upgrade()) else {
                        return;
                    };
                    if !inner.active {
                        return;
                    }
                    let size = component.window().size();
                    // SAFETY: estamos dentro del notificador de Slint, con su contexto
                    // OpenGL activo.
                    unsafe {
                        let fbo = gl.gl.get_parameter_i32(glow::DRAW_FRAMEBUFFER_BINDING);
                        if let Err(e) =
                            gl.render
                                .render::<()>(fbo, size.width as i32, size.height as i32, true)
                        {
                            eprintln!("rustream-player: error al dibujar: {e}");
                        }
                        // mpv cambia estado de OpenGL; devolvemos lo básico que usa femtovg.
                        gl.gl.bind_framebuffer(glow::FRAMEBUFFER, framebuffer(fbo));
                        gl.gl.viewport(0, 0, size.width as i32, size.height as i32);
                        gl.gl.use_program(None);
                        gl.gl.bind_vertex_array(None);
                        gl.gl.bind_buffer(glow::ARRAY_BUFFER, None);
                        gl.gl.active_texture(glow::TEXTURE0);
                        gl.gl.bind_texture(glow::TEXTURE_2D, None);
                        gl.gl.disable(glow::SCISSOR_TEST);
                        gl.gl.disable(glow::DEPTH_TEST);
                        gl.gl.enable(glow::BLEND);
                    }
                }
                RenderingState::AfterRendering => {
                    if let Some(gl) = inner.borrow().gl.as_ref() {
                        gl.render.report_swap();
                    }
                }
                RenderingState::RenderingTeardown => {
                    inner.borrow_mut().gl = None;
                }
                _ => {}
            })
            .map_err(Error::Notifier)
    }

    /// Activa o desactiva el dibujo del video (por ejemplo, al salir de la pantalla del
    /// reproductor). No pausa la reproducción.
    pub fn set_active(&self, active: bool) {
        self.inner.borrow_mut().active = active;
    }

    /// Empieza a reproducir una URL (HTTP, archivo local, etc.).
    pub fn load(&self, url: &str) -> Result<(), Error> {
        // Un error del video anterior ya no importa.
        let _ = self.take_load_error();
        self.mpv().command("loadfile", &[url, "replace"])?;
        self.mpv().set_property("pause", false)?;
        Ok(())
    }

    /// Por qué mpv no pudo abrir el video, si falló desde la última vez que se preguntó
    /// ([`Player::load`] solo lo pone en la cola: el error llega después, como evento).
    pub fn take_load_error(&self) -> Option<Error> {
        let mpv = self.mpv();
        let mut error = None;
        while let Some(event) = mpv.wait_event(0.0) {
            // De `LoadingFailed` a `Unsupported`: los errores de abrir y reproducir un archivo.
            if let Err(e @ libmpv2::Error::Raw(-18..=-13)) = event {
                error = Some(Error::Mpv(e));
            }
        }
        error
    }

    /// Detiene la reproducción y libera el archivo.
    pub fn stop(&self) -> Result<(), Error> {
        Ok(self.mpv().command("stop", &[])?)
    }

    pub fn set_paused(&self, paused: bool) -> Result<(), Error> {
        Ok(self.mpv().set_property("pause", paused)?)
    }

    pub fn toggle_pause(&self) -> Result<(), Error> {
        Ok(self.mpv().command("cycle", &["pause"])?)
    }

    /// Salta a una posición absoluta, en segundos.
    pub fn seek_to(&self, seconds: f64) -> Result<(), Error> {
        Ok(self
            .mpv()
            .command("seek", &[&format!("{seconds:.3}"), "absolute"])?)
    }

    /// Salta hacia adelante (positivo) o hacia atrás (negativo), en segundos.
    pub fn seek_by(&self, seconds: f64) -> Result<(), Error> {
        Ok(self
            .mpv()
            .command("seek", &[&format!("{seconds:.3}"), "relative"])?)
    }

    pub fn set_volume(&self, volume: f64) -> Result<(), Error> {
        let mpv = self.mpv();
        mpv.set_property("volume", volume.clamp(0.0, 130.0))?;
        Ok(mpv.set_property("mute", false)?)
    }

    pub fn toggle_mute(&self) -> Result<(), Error> {
        Ok(self.mpv().command("cycle", &["mute"])?)
    }

    pub fn set_speed(&self, speed: f64) -> Result<(), Error> {
        Ok(self.mpv().set_property("speed", speed.clamp(0.25, 4.0))?)
    }

    /// Idiomas preferidos para audio y subtítulos (códigos separados por comas, p. ej. "spa,eng").
    pub fn set_preferred_languages(&self, audio: &str, subtitles: &str) -> Result<(), Error> {
        let mpv = self.mpv();
        mpv.set_property("alang", audio)?;
        Ok(mpv.set_property("slang", subtitles)?)
    }

    /// Las pistas del archivo abierto, incluidos los subtítulos externos agregados.
    pub fn tracks(&self) -> Vec<Track> {
        let mpv = self.mpv();
        let count = mpv.get_property::<i64>("track-list/count").unwrap_or(0);
        let text = |i: i64, key: &str| -> Option<String> {
            mpv.get_property::<String>(&format!("track-list/{i}/{key}"))
                .ok()
                .filter(|v| !v.is_empty())
        };
        (0..count)
            .filter_map(|i| {
                let kind = match text(i, "type")?.as_str() {
                    "video" => TrackKind::Video,
                    "audio" => TrackKind::Audio,
                    "sub" => TrackKind::Subtitle,
                    _ => return None,
                };
                Some(Track {
                    id: mpv
                        .get_property::<i64>(&format!("track-list/{i}/id"))
                        .ok()?,
                    kind,
                    title: text(i, "title"),
                    lang: text(i, "lang"),
                    codec: text(i, "codec"),
                    selected: mpv
                        .get_property::<bool>(&format!("track-list/{i}/selected"))
                        .unwrap_or(false),
                    external: text(i, "external-filename"),
                })
            })
            .collect()
    }

    pub fn select_audio(&self, id: i64) -> Result<(), Error> {
        Ok(self.mpv().set_property("aid", id)?)
    }

    /// Elige una pista de subtítulos; `None` los desactiva.
    pub fn select_subtitle(&self, id: Option<i64>) -> Result<(), Error> {
        let mpv = self.mpv();
        match id {
            Some(id) => Ok(mpv.set_property("sid", id)?),
            None => Ok(mpv.set_property("sid", "no")?),
        }
    }

    /// Si mpv elige solo un subtítulo del archivo al abrirlo (según `slang`); con `false`, los
    /// videos arrancan sin subtítulos.
    pub fn set_auto_subtitles(&self, enabled: bool) -> Result<(), Error> {
        Ok(self
            .mpv()
            .set_property("sid", if enabled { "auto" } else { "no" })?)
    }

    /// Retraso de los subtítulos en segundos (positivo: aparecen más tarde).
    pub fn set_subtitle_delay(&self, seconds: f64) -> Result<(), Error> {
        Ok(self.mpv().set_property("sub-delay", seconds)?)
    }

    /// Tamaño de los subtítulos (1 = normal).
    pub fn set_subtitle_scale(&self, scale: f64) -> Result<(), Error> {
        Ok(self
            .mpv()
            .set_property("sub-scale", scale.clamp(0.3, 3.0))?)
    }

    /// Altura de los subtítulos: 100 = abajo de todo, menos = más arriba.
    pub fn set_subtitle_position(&self, position: i64) -> Result<(), Error> {
        Ok(self.mpv().set_property("sub-pos", position.clamp(0, 150))?)
    }

    /// Color y fondo de los subtítulos de texto (los ASS conservan su propio estilo).
    ///
    /// `color` es "#RRGGBB". Las cajas usan `opaque-box`, que existe también en el mpv de las
    /// distribuciones Linux más viejas: ahí el color de la caja es el del contorno.
    pub fn set_subtitle_style(
        &self,
        color: &str,
        background: SubtitleBackground,
    ) -> Result<(), Error> {
        let mpv = self.mpv();
        let (style, outline_color, outline_size, shadow, back_color) = match background {
            SubtitleBackground::Outline => {
                ("outline-and-shadow", "#FF000000", 2.0, 0.0, "#00000000")
            }
            SubtitleBackground::Shadow => {
                ("outline-and-shadow", "#C0000000", 0.6, 2.5, "#C0000000")
            }
            SubtitleBackground::Box => ("opaque-box", "#A0000000", 5.0, 0.0, "#00000000"),
            SubtitleBackground::Solid => ("opaque-box", "#FF000000", 5.0, 0.0, "#00000000"),
        };
        // Nombres viejos de las opciones (en mpv 0.38+ siguen como alias), para que funcione
        // también con el libmpv de Ubuntu 24.04 (0.37).
        mpv.set_property("sub-color", color)?;
        mpv.set_property("sub-border-style", style)?;
        mpv.set_property("sub-border-color", outline_color)?;
        mpv.set_property("sub-border-size", outline_size)?;
        mpv.set_property("sub-shadow-offset", shadow)?;
        mpv.set_property("sub-shadow-color", back_color)?;
        Ok(())
    }

    /// Agrega un subtítulo externo (URL o archivo) y lo elige.
    pub fn add_subtitle(&self, url: &str, title: &str, lang: &str) -> Result<(), Error> {
        Ok(self
            .mpv()
            .command("sub-add", &[url, "select", title, lang])?)
    }

    /// Nombre y tamaño del archivo abierto.
    pub fn media_info(&self) -> MediaInfo {
        let mpv = self.mpv();
        MediaInfo {
            filename: mpv
                .get_property::<String>("filename")
                .ok()
                .filter(|f| !f.is_empty()),
            size: mpv
                .get_property::<i64>("file-size")
                .ok()
                .and_then(|s| u64::try_from(s).ok()),
        }
    }

    /// Los capítulos del archivo abierto (vacío si no tiene).
    pub fn chapters(&self) -> Vec<Chapter> {
        let mpv = self.mpv();
        let count = mpv.get_property::<i64>("chapter-list/count").unwrap_or(0);
        (0..count)
            .filter_map(|i| {
                Some(Chapter {
                    title: mpv
                        .get_property::<String>(&format!("chapter-list/{i}/title"))
                        .unwrap_or_default(),
                    start: mpv
                        .get_property::<f64>(&format!("chapter-list/{i}/time"))
                        .ok()?,
                })
            })
            .collect()
    }

    /// Retraso del audio en segundos (positivo: se oye más tarde).
    pub fn set_audio_delay(&self, seconds: f64) -> Result<(), Error> {
        Ok(self.mpv().set_property("audio-delay", seconds)?)
    }

    /// Modo noche: sube las voces y baja los golpes de sonido, para escuchar a volumen bajo.
    pub fn set_night_mode(&self, on: bool) -> Result<(), Error> {
        Ok(self
            .mpv()
            .set_property("af", if on { NIGHT_FILTER } else { "" })?)
    }

    /// Agranda la imagen hasta llenar la ventana (recorta lo que sobra) en lugar de dejar barras
    /// negras.
    pub fn set_fill(&self, fill: bool) -> Result<(), Error> {
        Ok(self
            .mpv()
            .set_property("panscan", if fill { 1.0 } else { 0.0 })?)
    }

    /// Tamaño con el que se muestra el video (ya con su proporción), si se conoce.
    pub fn video_size(&self) -> Option<(i64, i64)> {
        let mpv = self.mpv();
        let width = mpv.get_property::<i64>("dwidth").ok()?;
        let height = mpv.get_property::<i64>("dheight").ok()?;
        (width > 0 && height > 0).then_some((width, height))
    }

    /// Lee el estado actual de la reproducción.
    pub fn status(&self) -> Status {
        let mpv = self.mpv();
        let idle = mpv.get_property::<bool>("idle-active").unwrap_or(false);
        Status {
            idle,
            volume: mpv.get_property::<f64>("volume").unwrap_or(100.0),
            muted: mpv.get_property::<bool>("mute").unwrap_or(false),
            eof: mpv.get_property::<bool>("eof-reached").unwrap_or(false),
            speed: mpv.get_property::<f64>("speed").unwrap_or(1.0),
            position: mpv.get_property::<f64>("time-pos").unwrap_or(0.0),
            duration: mpv.get_property::<f64>("duration").unwrap_or(0.0),
            paused: mpv.get_property::<bool>("pause").unwrap_or(false),
            buffering: mpv
                .get_property::<bool>("paused-for-cache")
                .unwrap_or(false)
                || idle,
        }
    }

    fn mpv(&self) -> &'static Mpv {
        self.inner.borrow().mpv
    }
}

fn framebuffer(fbo: i32) -> Option<glow::NativeFramebuffer> {
    std::num::NonZeroU32::new(fbo as u32).map(glow::NativeFramebuffer)
}

/// Crea el contexto de render de mpv usando el contexto OpenGL de Slint.
fn setup_gl<C: ComponentHandle + 'static>(
    inner: &Rc<RefCell<Inner>>,
    weak: slint::Weak<C>,
    api: &GraphicsAPI<'_>,
) -> Result<(), String> {
    let GraphicsAPI::NativeOpenGL { get_proc_address } = api else {
        return Err("el renderer de Slint no es OpenGL; usar select_backend()".into());
    };

    // SAFETY: Slint nos da el contexto activo y su función para resolver símbolos.
    let gl = unsafe { glow::Context::from_loader_function_cstr(|name| get_proc_address(name)) };

    // mpv resuelve las funciones de OpenGL solo mientras se crea el contexto de render,
    // así que le pasamos un puntero a la función de Slint que es válido durante esta llamada.
    let loader: &dyn Fn(&CStr) -> *const c_void = *get_proc_address;
    let loader_ptr = &loader as *const &dyn Fn(&CStr) -> *const c_void as usize;

    fn get_proc(ctx: &usize, name: &str) -> *mut c_void {
        let Ok(name) = CString::new(name) else {
            return std::ptr::null_mut();
        };
        // SAFETY: `ctx` apunta a `loader`, vivo durante `create_render_context`.
        let loader = unsafe { &*(*ctx as *const &dyn Fn(&CStr) -> *const c_void) };
        loader(&name) as *mut c_void
    }

    let mpv = inner.borrow().mpv;
    let mut render = mpv
        .create_render_context(vec![
            RenderParam::ApiType(RenderParamApiType::OpenGl),
            RenderParam::InitParams(OpenGLInitParams {
                get_proc_address: get_proc,
                ctx: loader_ptr,
            }),
        ])
        .map_err(|e| format!("no se pudo crear el contexto de render de mpv: {e}"))?;

    // Cuando mpv tiene un cuadro nuevo, pedimos a Slint que redibuje la ventana.
    render.set_update_callback(move || {
        let weak = weak.clone();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(c) = weak.upgrade() {
                c.window().request_redraw();
            }
        });
    });

    inner.borrow_mut().gl = Some(GlState { gl, render });
    Ok(())
}
