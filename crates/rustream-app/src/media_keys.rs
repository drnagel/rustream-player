//! Teclas multimedia (teclado, auriculares) y "Ahora suena" del sistema: el Centro de control en
//! macOS, el panel de volumen en Windows y MPRIS en Linux.

use std::time::{Duration, Instant};

use slint::winit_030::WinitWindowAccessor;
use slint::ComponentHandle;
use souvlaki::{
    MediaControlEvent as Event, MediaControls, MediaMetadata, MediaPlayback, MediaPosition,
    PlatformConfig, SeekDirection,
};

use crate::{AppWindow, PlayerState};

/// Lo que saltan "adelantar" y "atrasar" cuando el sistema no dice cuánto.
const SKIP: f32 = 10.0;
/// Diferencia con la posición esperada que cuenta como un salto (el sistema avanza solo la
/// posición mientras se reproduce).
const DRIFT: f64 = 1.5;

/// Lo que se muestra en "Ahora suena".
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NowPlaying {
    pub title: String,
    pub subtitle: String,
    pub cover: String,
    pub duration: f64,
}

pub struct MediaKeys {
    controls: MediaControls,
    shown: NowPlaying,
    /// Si se reproducía, la posición y cuándo se avisó.
    state: Option<(bool, f64, Instant)>,
}

impl MediaKeys {
    pub fn new(app: &AppWindow) -> Option<MediaKeys> {
        let config = PlatformConfig {
            display_name: "Rustream Player",
            dbus_name: "rustream_player",
            hwnd: window_handle(app),
        };
        // En Windows no se puede crear sin la ventana.
        if cfg!(target_os = "windows") && config.hwnd.is_none() {
            return None;
        }
        let mut controls = match MediaControls::new(config) {
            Ok(controls) => controls,
            Err(error) => {
                eprintln!("[teclas] no disponibles: {error:?}");
                return None;
            }
        };
        let weak = app.as_weak();
        let attached = controls.attach(move |event| {
            let _ = weak.upgrade_in_event_loop(move |app| handle(&app, event));
        });
        if let Err(error) = attached {
            eprintln!("[teclas] no disponibles: {error:?}");
            return None;
        }
        Some(MediaKeys {
            controls,
            shown: NowPlaying::default(),
            state: None,
        })
    }

    /// Actualiza lo que muestra el sistema, solo si cambió algo.
    pub fn update(&mut self, now: &NowPlaying, playing: bool, position: f64) {
        if *now != self.shown {
            self.shown = now.clone();
            self.state = None;
            let text = |s: &'_ str| (!s.is_empty()).then(|| s.to_string());
            let (subtitle, cover) = (text(&now.subtitle), text(&now.cover));
            let _ = self.controls.set_metadata(MediaMetadata {
                title: Some(&now.title),
                artist: subtitle.as_deref(),
                album: None,
                cover_url: cover.as_deref(),
                duration: (now.duration > 0.0).then(|| Duration::from_secs_f64(now.duration)),
            });
        }
        let moved = match self.state {
            Some((was_playing, from, at)) => {
                let expected = if was_playing {
                    from + at.elapsed().as_secs_f64()
                } else {
                    from
                };
                // Cada tanto se corrige igual (por la velocidad de reproducción).
                was_playing != playing || (expected - position).abs() > DRIFT
            }
            None => true,
        };
        if moved {
            self.state = Some((playing, position, Instant::now()));
            let progress = Some(MediaPosition(Duration::from_secs_f64(position.max(0.0))));
            let _ = self.controls.set_playback(if playing {
                MediaPlayback::Playing { progress }
            } else {
                MediaPlayback::Paused { progress }
            });
        }
    }
}

impl Drop for MediaKeys {
    fn drop(&mut self) {
        let _ = self.controls.set_metadata(MediaMetadata::default());
        let _ = self.controls.set_playback(MediaPlayback::Stopped);
        // `MediaControls` suelta las teclas al destruirse.
    }
}

fn handle(app: &AppWindow, event: Event) {
    let state = app.global::<PlayerState>();
    let seconds = |direction, amount: f32| match direction {
        SeekDirection::Forward => amount,
        SeekDirection::Backward => -amount,
    };
    match event {
        Event::Toggle => state.invoke_toggle_play(),
        Event::Play if !state.get_playing() => state.invoke_toggle_play(),
        Event::Pause | Event::Stop if state.get_playing() => state.invoke_toggle_play(),
        Event::Next if state.get_has_next() => state.invoke_next(),
        Event::Previous => state.invoke_seek(0.0),
        Event::Seek(direction) => state.invoke_skip(seconds(direction, SKIP)),
        Event::SeekBy(direction, by) => state.invoke_skip(seconds(direction, by.as_secs_f32())),
        Event::SetPosition(position) => state.invoke_seek_time(position.0.as_secs_f32()),
        Event::Raise => {
            app.window().with_winit_window(|w| w.focus_window());
        }
        _ => {}
    }
}

/// La ventana de Windows (`HWND`); en los demás sistemas no hace falta.
fn window_handle(app: &AppWindow) -> Option<*mut std::ffi::c_void> {
    #[cfg(target_os = "windows")]
    {
        use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        app.window()
            .with_winit_window(|w| match w.window_handle().ok()?.as_raw() {
                RawWindowHandle::Win32(handle) => Some(handle.hwnd.get() as *mut std::ffi::c_void),
                _ => None,
            })
            .flatten()
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = app;
        None
    }
}
