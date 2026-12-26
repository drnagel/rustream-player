//! Lo que acompaña a la reproducción: pantalla encendida, siguiente episodio automático,
//! capítulos ("Saltar intro"), teclas multimedia, ventana flotante, imagen y audio, y miniaturas
//! de la barra de tiempo.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use rustream_env::stremio_core::models::common::Loadable;
use rustream_player::{Chapter, Status, Thumbnailer, TrackKind};
use slint::winit_030::winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use slint::winit_030::WinitWindowAccessor;
use slint::{ComponentHandle, Image, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel};

use super::{cast_ui, delay_label, with, with_model, Playback};
use crate::awake::Awake;
use crate::i18n::{tr, trf};
use crate::media_keys::{MediaKeys, NowPlaying};
use crate::{AppWindow, PlayerState};

/// Segundos que se esperan antes de pasar solo al siguiente episodio.
const NEXT_DELAY: u64 = 10;
/// Un capítulo más largo que esto no es una intro (hay películas con un capítulo "Opening" que
/// ya es parte de la historia).
const MAX_SKIP: f64 = 240.0;
/// Miniaturas que se guardan en memoria (unos 0,35 MB cada una).
const MAX_THUMBS: usize = 120;
/// Ancho de la ventana flotante y separación del borde de la pantalla (lógicos).
const MINI_WIDTH: f64 = 480.0;
const MINI_MARGIN: f64 = 24.0;

#[derive(Default)]
pub(super) struct Extras {
    awake: Option<Awake>,
    keys: Option<MediaKeys>,
    /// Ya se intentó crear `keys` en esta reproducción.
    keys_tried: bool,
    thumbs: Option<Thumbs>,
    /// Cuenta los videos abiertos, para ignorar miniaturas de uno anterior.
    generation: u64,
    /// Ventana antes de achicarla: posición, tamaño y si estaba maximizada.
    mini: Option<Before>,
}

struct Thumbs {
    maker: Thumbnailer,
    images: HashMap<i64, Image>,
}

struct Before {
    position: Option<PhysicalPosition<i32>>,
    size: PhysicalSize<u32>,
    maximized: bool,
}

/// Lo de cada video (dentro de `Session`).
#[derive(Default)]
pub(super) struct VideoExtras {
    chapters: Vec<Chapter>,
    chapters_read: bool,
    audio_delay: f64,
    /// Desde cuándo corre la cuenta para el siguiente episodio.
    countdown: Option<Instant>,
    /// Ya se decidió si pasar solo (o se canceló) en este final.
    countdown_done: bool,
}

/// Qué es un capítulo que se puede saltar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Skip {
    Recap,
    Intro,
    Credits,
}

/// Si el nombre de un capítulo dice que es una intro, un resumen o los créditos.
fn skip_kind(title: &str) -> Option<Skip> {
    let lower = title.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let any = |list: &[&str]| words.iter().any(|w| list.contains(w));
    // "Opening credits" es la intro: se mira antes que los créditos.
    if any(&["recap", "previously", "anteriormente", "resumen"]) {
        Some(Skip::Recap)
    } else if any(&["intro", "opening", "op", "apertura"])
        || lower.contains("title sequence")
        || lower.contains("main title")
    {
        Some(Skip::Intro)
    } else if any(&["credits", "créditos", "creditos", "ending", "ed", "outro"]) {
        Some(Skip::Credits)
    } else {
        None
    }
}

/// El capítulo que se está viendo.
fn chapter_at(chapters: &[Chapter], time: f64) -> Option<usize> {
    // Un margen: al saltar al comienzo de un capítulo, mpv puede quedar un cuadro antes.
    chapters.iter().rposition(|c| c.start <= time + 0.25)
}

/// Si en `time` hay algo para saltar: qué es y hasta qué segundo. Los créditos sin otro capítulo
/// después no se saltan (para eso está el siguiente episodio).
fn skip_at(chapters: &[Chapter], time: f64) -> Option<(Skip, f64)> {
    let index = chapter_at(chapters, time)?;
    let kind = skip_kind(&chapters[index].title)?;
    let end = chapters.get(index + 1)?.start;
    (end - chapters[index].start <= MAX_SKIP && end - time > 1.0).then_some((kind, end))
}

/// Los tramos que se pueden saltar de un archivo, para la página web: qué es cada uno, desde qué
/// segundo y hasta cuál.
pub fn skip_ranges(chapters: &[(f64, String)]) -> Vec<(&'static str, f64, f64)> {
    let ranges = chapters.windows(2).filter_map(|pair| {
        let (start, end) = (pair[0].0, pair[1].0);
        let kind = match skip_kind(&pair[0].1)? {
            Skip::Recap => "recap",
            Skip::Intro => "intro",
            Skip::Credits => "credits",
        };
        (end > start && end - start <= MAX_SKIP).then_some((kind, start, end))
    });
    ranges.collect()
}

/// Cada cuántos segundos hay una miniatura.
fn thumb_step(duration: f64) -> f64 {
    (duration / 300.0).max(2.0)
}

pub(super) fn connect(state: &PlayerState) {
    state.on_cancel_next(|| {
        with(|p| {
            if let Some(session) = p.session.as_mut() {
                session.extras.countdown = None;
                session.extras.countdown_done = true;
            }
            if let Some(app) = p.app.upgrade() {
                app.global::<PlayerState>().set_next_countdown(-1);
            }
        });
    });
    state.on_skip_chapter(|| {
        with(|p| {
            let time = p.player.status().position;
            let target = p
                .session
                .as_ref()
                .and_then(|s| skip_at(&s.extras.chapters, time));
            if let Some((_, end)) = target {
                p.seek_seconds(end);
            }
        });
    });
    state.on_seek_time(|seconds| {
        with(|p| p.seek_seconds(f64::from(seconds)));
    });
    state.on_change_audio_delay(|step| {
        with(|p| {
            let delay = match p.session.as_ref() {
                Some(session) => session.extras.audio_delay + f64::from(step),
                None => return,
            };
            p.set_audio_delay(delay);
        });
    });
    state.on_reset_audio_delay(|| {
        with(|p| p.set_audio_delay(0.0));
    });
    state.on_toggle_fill(|| {
        with(|p| {
            let fill = {
                let mut settings = p.settings.borrow_mut();
                settings.fill_screen = !settings.fill_screen;
                let _ = settings.save();
                settings.fill_screen
            };
            p.apply_fill();
            p.notify(if fill {
                tr("Filling the screen").to_string()
            } else {
                tr("Showing the whole picture").to_string()
            });
        });
    });
    state.on_hover_seek(|fraction| {
        with(|p| p.hover_seek(f64::from(fraction)));
    });
    state.on_toggle_mini(|| {
        let Some(app) = with(|p| p.app.upgrade()).flatten() else {
            return;
        };
        if app.get_mini() {
            leave_mini(&app);
        } else {
            enter_mini(&app);
        }
    });
}

impl Playback {
    /// Salta a un segundo del video (también si se está transmitiendo).
    fn seek_seconds(&mut self, seconds: f64) {
        let duration = self.player.status().duration;
        if duration > 0.0 {
            if self.cast_seek(None, Some(seconds / duration)) {
                return;
            }
            let _ = self.player.seek_to(seconds);
            self.report_seek(seconds, duration);
        }
    }

    fn set_audio_delay(&mut self, delay: f64) {
        let delay = ((delay * 10.0).round() / 10.0).clamp(-10.0, 10.0);
        let Some(session) = self.session.as_mut() else {
            return;
        };
        session.extras.audio_delay = delay;
        let _ = self.player.set_audio_delay(delay);
        let label = delay_label(delay);
        if let Some(app) = self.app.upgrade() {
            let state = app.global::<PlayerState>();
            state.set_audio_delay(delay as f32);
            state.set_audio_delay_label(label.as_str().into());
        }
        self.notify(trf("Audio delay: {}", &[&label]));
    }

    /// Llenar la pantalla o mostrar la imagen entera, según lo elegido.
    pub(super) fn apply_fill(&self) {
        let fill = self.settings.borrow().fill_screen;
        let _ = self.player.set_fill(fill);
        if let Some(app) = self.app.upgrade() {
            app.global::<PlayerState>().set_fill_screen(fill);
        }
    }

    /// Se abrió otro video: vuelve todo al comienzo.
    pub(super) fn reset_extras(&mut self, state: &PlayerState) {
        self.extras.thumbs = None;
        self.extras.generation += 1;
        let _ = self.player.set_audio_delay(0.0);
        self.apply_fill();
        state.set_audio_delay(0.0);
        state.set_audio_delay_label(delay_label(0.0).into());
        state.set_next_countdown(-1);
        state.set_skip_label("".into());
        state.set_chapter_marks(ModelRc::default());
        state.set_has_thumb(false);
        state.set_hover_time("".into());
        state.set_hover_chapter("".into());
    }

    /// Se cerró el reproductor.
    pub(super) fn stop_extras(&mut self) {
        self.extras.awake = None;
        self.extras.keys = None;
        self.extras.keys_tried = false;
        self.extras.thumbs = None;
        self.extras.generation += 1;
    }

    /// Cuatro veces por segundo, con mpv reproduciendo (`status`) o transmitiendo (`None`).
    pub(super) fn tick_extras(&mut self, app: &AppWindow, status: Option<&Status>) {
        let state = app.global::<PlayerState>();
        // Mientras se transmite, el video no se ve acá: la pantalla se puede apagar.
        let watching = status.is_some_and(|s| !s.paused && !s.eof && !s.idle);
        if watching != self.extras.awake.is_some() {
            self.extras.awake = watching.then(Awake::new).flatten();
        }
        self.update_keys(app, status);
        if let Some(status) = status {
            self.update_chapters(&state, status);
            self.update_countdown(&state);
        } else {
            state.set_skip_label("".into());
            state.set_next_countdown(-1);
        }
    }

    fn update_keys(&mut self, app: &AppWindow, status: Option<&Status>) {
        if self.session.is_none() {
            return;
        }
        if !self.extras.keys_tried {
            self.extras.keys_tried = true;
            self.extras.keys = MediaKeys::new(app);
        }
        let Some(keys) = self.extras.keys.as_mut() else {
            return;
        };
        let item = if app.get_playing_link() {
            app.get_link_item()
        } else {
            app.get_selected()
        };
        let state = app.global::<PlayerState>();
        let (position, duration) = match status {
            Some(status) => (status.position, status.duration),
            None => {
                let duration = self.player.status().duration;
                (f64::from(state.get_position()) * duration, duration)
            }
        };
        let now = NowPlaying {
            title: item.name.to_string(),
            subtitle: state.get_episode().to_string(),
            cover: item.poster_url.to_string(),
            duration,
        };
        keys.update(&now, state.get_playing(), position);
    }

    fn update_chapters(&mut self, state: &PlayerState, status: &Status) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let extras = &mut session.extras;
        if !extras.chapters_read && status.duration > 0.0 {
            extras.chapters_read = true;
            extras.chapters = self.player.chapters();
            // El que empieza en 0 no necesita marca.
            let marks: Vec<f32> = extras
                .chapters
                .iter()
                .map(|c| (c.start / status.duration) as f32)
                .filter(|at| *at > 0.002 && *at < 0.998)
                .collect();
            state.set_chapter_marks(ModelRc::new(VecModel::from(marks)));
        }
        let label = match skip_at(&extras.chapters, status.position) {
            Some((Skip::Recap, _)) => tr("Skip recap"),
            Some((Skip::Intro, _)) => tr("Skip intro"),
            Some((Skip::Credits, _)) => tr("Skip credits"),
            None => "",
        };
        if state.get_skip_label() != label {
            state.set_skip_label(label.into());
        }
    }

    /// El idioma de la pista de audio que suena, si el archivo lo dice.
    pub(super) fn playing_language(&self) -> Option<&'static str> {
        self.player
            .tracks()
            .iter()
            .find(|t| t.kind == TrackKind::Audio && t.selected)
            .and_then(super::track_language)
            .filter(|l| *l != "No language")
    }

    /// Al terminar un episodio, cuenta para pasar solo al siguiente.
    fn update_countdown(&mut self, state: &PlayerState) {
        let auto = self.settings.borrow().auto_next;
        let ended = self.session.as_ref().is_some_and(|s| s.ended);
        let playing = ended.then(|| self.playing_language()).flatten();
        let Some(session) = self.session.as_mut() else {
            return;
        };
        if !session.ended {
            if session.extras.countdown.take().is_some() || session.extras.countdown_done {
                session.extras.countdown_done = false;
                state.set_next_countdown(-1);
            }
            return;
        }
        if let Some(since) = session.extras.countdown {
            let left = NEXT_DELAY.saturating_sub(since.elapsed().as_secs());
            state.set_next_countdown(left as i32);
            if left == 0 {
                session.extras.countdown = None;
                // Fuera de este préstamo: `next` abre otra sesión.
                slint::Timer::single_shot(Duration::ZERO, super::next);
            }
        } else if auto && session.core && !session.extras.countdown_done {
            // Sin una fuente parecida habría que elegirla a mano: no se pasa solo.
            let ready = with_model(|model| {
                let next = model.player.next_streams.as_ref();
                match next.and_then(|n| n.content.as_ref()) {
                    // Todavía no llegaron las fuentes: se vuelve a mirar.
                    Some(Loadable::Loading) => None,
                    _ => Some(super::next_stream(model, playing).is_some()),
                }
            })
            .flatten();
            session.extras.countdown_done = ready.is_some();
            if ready == Some(true) {
                session.extras.countdown = Some(Instant::now());
                state.set_next_countdown(NEXT_DELAY as i32);
            }
        }
    }

    /// El archivo completo en el disco de lo que se está viendo, si lo hay.
    fn file_on_disk(&self) -> Option<PathBuf> {
        if let Some(path) = cast_ui::local_file(self.current_url.as_deref()?) {
            return Some(path);
        }
        let (hash, file) = self.session.as_ref()?.torrent.as_ref()?;
        self.server.as_ref()?.complete_file(hash, *file)
    }

    /// El mouse está sobre la barra de tiempo, en `fraction` (de 0 a 1).
    fn hover_seek(&mut self, fraction: f64) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        let state = app.global::<PlayerState>();
        let duration = self.player.status().duration;
        if duration <= 0.0 {
            state.set_hover_time("".into());
            state.set_has_thumb(false);
            return;
        }
        let time = fraction.clamp(0.0, 1.0) * duration;
        state.set_hover_time(crate::format_time(time).into());
        let chapter = self.session.as_ref().and_then(|s| {
            let chapters = &s.extras.chapters;
            Some(chapters[chapter_at(chapters, time)?].title.clone())
        });
        state.set_hover_chapter(chapter.unwrap_or_default().into());

        if self.extras.thumbs.is_none() {
            let Some(path) = self.file_on_disk() else {
                state.set_has_thumb(false);
                return;
            };
            let step = thumb_step(duration);
            let generation = self.extras.generation;
            let maker = Thumbnailer::new(path, move |time, jpeg| {
                let Some(pixels) = decode(&jpeg) else { return };
                let _ = slint::invoke_from_event_loop(move || {
                    with(|p| p.add_thumb((time / step).round() as i64, generation, pixels));
                });
            });
            self.extras.thumbs = Some(Thumbs {
                maker,
                images: HashMap::new(),
            });
        }
        let Some(thumbs) = &self.extras.thumbs else {
            return;
        };
        let step = thumb_step(duration);
        let key = (time / step).floor() as i64;
        match thumbs.images.get(&key) {
            Some(image) => {
                state.set_hover_thumb(image.clone());
                state.set_has_thumb(true);
            }
            // Mientras llega queda la anterior: mejor que un parpadeo.
            None => thumbs.maker.request(key as f64 * step),
        }
    }

    fn add_thumb(&mut self, key: i64, generation: u64, pixels: SharedPixelBuffer<Rgba8Pixel>) {
        if generation != self.extras.generation {
            return;
        }
        let Some(thumbs) = self.extras.thumbs.as_mut() else {
            return;
        };
        if thumbs.images.len() >= MAX_THUMBS {
            thumbs.images.clear();
        }
        let image = Image::from_rgba8(pixels);
        thumbs.images.insert(key, image.clone());
        if let Some(app) = self.app.upgrade() {
            let state = app.global::<PlayerState>();
            state.set_hover_thumb(image);
            state.set_has_thumb(true);
        }
    }

    /// Un archivo de subtítulos que se soltó sobre el video.
    pub(super) fn add_subtitle_file(&mut self, path: &std::path::Path) {
        let name = path
            .file_stem()
            .map_or(String::new(), |n| n.to_string_lossy().into_owned());
        if let Some(session) = self.session.as_mut() {
            session.subtitles_chosen = true;
        }
        match self.player.add_subtitle(&path.to_string_lossy(), &name, "") {
            Ok(()) => self.notify(trf("Subtitles: {}", &[&name])),
            Err(_) => self.notify(tr("Couldn't load the subtitle").to_string()),
        }
        self.force_tracks_refresh();
    }
}

fn decode(jpeg: &[u8]) -> Option<SharedPixelBuffer<Rgba8Pixel>> {
    let rgba = image::load_from_memory(jpeg).ok()?.to_rgba8();
    Some(SharedPixelBuffer::clone_from_slice(
        rgba.as_raw(),
        rgba.width(),
        rgba.height(),
    ))
}

// ---------------------------------------------------------------------------------------------
// Ventana flotante
// ---------------------------------------------------------------------------------------------

fn enter_mini(app: &AppWindow) {
    if app.window().is_fullscreen() {
        // Salir de la pantalla completa tiene una animación: se achica cuando termina.
        app.window().set_fullscreen(false);
        let weak = app.as_weak();
        slint::Timer::single_shot(Duration::from_millis(900), move || {
            if let Some(app) = weak.upgrade().filter(|a| a.get_page() == 2) {
                enter_mini(&app);
            }
        });
        return;
    }
    let before = app.window().with_winit_window(|w| Before {
        position: w.outer_position().ok(),
        size: w.inner_size(),
        maximized: w.is_maximized(),
    });
    let Some(before) = before else { return };
    let ratio = with(|p| {
        let size = p.player.video_size();
        p.extras.mini = Some(before);
        size
    })
    .flatten()
    .map_or(16.0 / 9.0, |(w, h)| w as f64 / h as f64);
    crate::window_size::pause(true);
    // Primero el mínimo nuevo de la ventana; el tamaño, cuando ya se aplicó.
    app.set_mini(true);
    let weak = app.as_weak();
    slint::Timer::single_shot(Duration::from_millis(60), move || {
        let Some(app) = weak.upgrade().filter(|a| a.get_mini()) else {
            return;
        };
        app.window().with_winit_window(|w| {
            w.set_maximized(false);
            let scale = w.scale_factor();
            let height = (MINI_WIDTH / ratio).clamp(200.0, 480.0);
            let size = LogicalSize::new(MINI_WIDTH, height);
            let _ = w.request_inner_size(size);
            if let Some(monitor) = w.current_monitor() {
                let size: PhysicalSize<f64> = size.to_physical(scale);
                let title = w.outer_size().height as f64 - w.inner_size().height as f64;
                let margin = MINI_MARGIN * scale;
                // Abajo a la derecha, por encima de la barra de tareas o el Dock.
                let x = monitor.position().x as f64 + monitor.size().width as f64;
                let y = monitor.position().y as f64 + monitor.size().height as f64;
                w.set_outer_position(PhysicalPosition::new(
                    x - size.width - margin,
                    y - size.height - title.max(0.0) - margin - 72.0 * scale,
                ));
            }
        });
    });
}

/// Vuelve al tamaño y al lugar de antes.
pub(super) fn leave_mini(app: &AppWindow) {
    let Some(before) = with(|p| p.extras.mini.take()).flatten() else {
        return;
    };
    // Primero el mínimo de siempre: Slint lo aplica un momento después y agranda la ventana hasta
    // ahí, así que el tamaño de antes se pide cuando eso ya pasó.
    app.set_mini(false);
    let weak = app.as_weak();
    slint::Timer::single_shot(Duration::from_millis(60), move || {
        let Some(app) = weak.upgrade().filter(|a| !a.get_mini()) else {
            return;
        };
        app.window().with_winit_window(|w| {
            let _ = w.request_inner_size(before.size);
            if let Some(position) = before.position {
                w.set_outer_position(position);
            }
            if before.maximized {
                w.set_maximized(true);
            }
        });
    });
    // Los avisos de tamaño llegan un rato después.
    slint::Timer::single_shot(Duration::from_millis(400), || {
        crate::window_size::pause(false);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chapter(title: &str, start: f64) -> Chapter {
        Chapter {
            title: title.into(),
            start,
        }
    }

    #[test]
    fn chapter_names() {
        assert_eq!(skip_kind("Intro"), Some(Skip::Intro));
        assert_eq!(skip_kind("Opening Credits"), Some(Skip::Intro));
        assert_eq!(skip_kind("OP"), Some(Skip::Intro));
        assert_eq!(skip_kind("Previously on…"), Some(Skip::Recap));
        assert_eq!(skip_kind("End credits"), Some(Skip::Credits));
        assert_eq!(skip_kind("Créditos"), Some(Skip::Credits));
        assert_eq!(skip_kind("Chapter 1"), None);
        // Palabras enteras: "Introducing", "Hopeless", "Edward".
        assert_eq!(skip_kind("Introducing Edward"), None);
        assert_eq!(skip_kind("Hopeless"), None);
    }

    #[test]
    fn skips_the_intro() {
        let chapters = [
            chapter("Episode", 0.0),
            chapter("Intro", 60.0),
            chapter("Part 2", 150.0),
            chapter("Credits", 1500.0),
        ];
        assert_eq!(skip_at(&chapters, 30.0), None);
        assert_eq!(skip_at(&chapters, 59.9), Some((Skip::Intro, 150.0)));
        assert_eq!(skip_at(&chapters, 100.0), Some((Skip::Intro, 150.0)));
        assert_eq!(skip_at(&chapters, 149.5), None);
        // Los créditos son lo último: no hay a dónde saltar.
        assert_eq!(skip_at(&chapters, 1510.0), None);
        let listed = chapters.map(|c| (c.start, c.title));
        assert_eq!(skip_ranges(&listed), [("intro", 60.0, 150.0)]);
        // Un "Opening" de media hora es parte de la película.
        let long = [chapter("Opening", 0.0), chapter("Middle", 1800.0)];
        assert_eq!(skip_at(&long, 10.0), None);
    }
}
