#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod bridge;
mod images;

use rustream_env::DesktopEnv;
use rustream_player::Player;
use slint::ComponentHandle;

slint::include_modules!();

/// Video de prueba de la Fase 1 (tráiler de Sintel, Blender Foundation, CC BY 3.0).
/// Se puede cambiar con la variable de entorno `RUSTREAM_VIDEO` (URL o archivo local).
const TEST_VIDEO: &str = "https://download.blender.org/durian/trailer/sintel_trailer-720p.mp4";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!(
        "Rustream Player {} (env {}, player {}, server {})",
        env!("CARGO_PKG_VERSION"),
        rustream_env::VERSION,
        rustream_player::VERSION,
        rustream_server::VERSION,
    );

    // Datos locales (perfil, addons, biblioteca) y caché de imágenes.
    let data_dir = dirs::data_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("Rustream");
    let cache_dir = dirs::cache_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("Rustream")
        .join("images");
    DesktopEnv::init(data_dir)?;
    let (runtime, rx) = rustream_env::model::start_runtime()?;

    rustream_player::select_backend()?;
    let app = AppWindow::new()?;
    let player = Player::new()?;
    player.attach(&app)?;

    bridge::start(&app, runtime, rx, cache_dir);

    // Reproduce una fuente: muestra el reproductor y le pasa la URL a mpv.
    let play = {
        let player = player.clone();
        let weak = app.as_weak();
        move |url: &str| {
            let Some(app) = weak.upgrade() else { return };
            player.set_active(true);
            let error = match player.load(url) {
                Ok(()) => String::new(),
                Err(e) => format!("No se pudo reproducir: {e}"),
            };
            let state = app.global::<PlayerState>();
            state.set_error(error.into());
            state.set_position(0.0);
            state.set_time_label("".into());
            app.set_page(2);
        }
    };
    app.on_play_stream({
        let play = play.clone();
        move |source| {
            if source.playable {
                play(&source.url);
            }
        }
    });
    app.on_play_first({
        let play = play.clone();
        move || {
            if let Some(source) = bridge::first_playable() {
                play(&source.url);
            }
        }
    });

    let state = app.global::<PlayerState>();

    state.on_start({
        let player = player.clone();
        let weak = app.as_weak();
        move || {
            let url = std::env::var("RUSTREAM_VIDEO").unwrap_or_else(|_| TEST_VIDEO.into());
            player.set_active(true);
            let error = match player.load(&url) {
                Ok(()) => String::new(),
                Err(e) => format!("No se pudo reproducir: {e}"),
            };
            if let Some(app) = weak.upgrade() {
                app.global::<PlayerState>().set_error(error.into());
            }
        }
    });

    state.on_stop({
        let player = player.clone();
        let weak = app.as_weak();
        move || {
            let _ = player.stop();
            player.set_active(false);
            if let Some(app) = weak.upgrade() {
                app.window().set_fullscreen(false);
            }
        }
    });

    state.on_toggle_play({
        let player = player.clone();
        move || {
            let _ = player.toggle_pause();
        }
    });

    state.on_seek({
        let player = player.clone();
        move |fraction| {
            let duration = player.status().duration;
            if duration > 0.0 {
                let _ = player.seek_to(fraction as f64 * duration);
            }
        }
    });

    state.on_skip({
        let player = player.clone();
        move |seconds| {
            let _ = player.seek_by(seconds as f64);
        }
    });

    state.on_toggle_fullscreen({
        let weak = app.as_weak();
        move || {
            if let Some(app) = weak.upgrade() {
                let window = app.window();
                window.set_fullscreen(!window.is_fullscreen());
            }
        }
    });

    // Actualiza los controles con el estado de mpv cuatro veces por segundo.
    let poll = slint::Timer::default();
    poll.start(
        slint::TimerMode::Repeated,
        std::time::Duration::from_millis(250),
        {
            let player = player.clone();
            let weak = app.as_weak();
            move || {
                let Some(app) = weak.upgrade() else { return };
                if app.get_page() != 2 {
                    return;
                }
                let status = player.status();
                let state = app.global::<PlayerState>();
                state.set_playing(!status.paused);
                state.set_buffering(status.buffering);
                let position = if status.duration > 0.0 {
                    (status.position / status.duration) as f32
                } else {
                    0.0
                };
                state.set_position(position);
                state.set_time_label(
                    format!(
                        "{}  /  {}",
                        format_time(status.position),
                        format_time(status.duration)
                    )
                    .into(),
                );
            }
        },
    );

    // Solo para desarrollo: RUSTREAM_OPEN=tipo/id abre un detalle (p. ej. series/tt0903747) y
    // RUSTREAM_SEARCH=texto hace una búsqueda.
    if let Ok(open) = std::env::var("RUSTREAM_OPEN") {
        if let Some((kind, id)) = open.split_once('/') {
            app.set_page(1);
            app.invoke_open_title(Title {
                id: id.into(),
                kind: kind.into(),
                name: id.into(),
                ..Default::default()
            });
        }
    } else if let Ok(query) = std::env::var("RUSTREAM_SEARCH") {
        app.set_search_query(query.as_str().into());
        app.set_page(3);
        app.invoke_search(query.into());
    }

    // Solo para desarrollo: RUSTREAM_PAGE=2 abre el reproductor con el video de prueba.
    if let Ok(page) = std::env::var("RUSTREAM_PAGE") {
        let page: i32 = page.parse().unwrap_or(0);
        app.set_page(page);
        if page == 2 {
            state.invoke_start();
        }
    }

    app.run()?;
    Ok(())
}

/// Convierte segundos a "h:mm:ss" o "m:ss".
fn format_time(seconds: f64) -> String {
    let total = seconds.max(0.0) as u64;
    let (h, m, s) = (total / 3600, (total % 3600) / 60, total % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::format_time;

    #[test]
    fn formats_time() {
        assert_eq!(format_time(0.0), "0:00");
        assert_eq!(format_time(65.4), "1:05");
        assert_eq!(format_time(3725.0), "1:02:05");
        assert_eq!(format_time(-3.0), "0:00");
    }
}
