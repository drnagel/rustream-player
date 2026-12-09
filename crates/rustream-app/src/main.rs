#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod addons;
mod bridge;
mod cast;
mod history;
mod images;
mod links;
#[cfg(target_os = "macos")]
mod macos;
mod mouse;
mod playback;
mod settings;
mod streams;
mod updates;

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

    #[cfg(target_os = "macos")]
    macos::extend_path();

    // Un enlace stremio:// o rustream:// (botón "Install" de un sitio de addons). Si Rustream ya
    // está abierto, se lo pasa a esa ventana y esta instancia termina.
    let link = links::from_args(std::env::args().skip(1));
    if let Some(link) = &link {
        if links::forward_to_running(link) {
            return Ok(());
        }
    }

    // Datos locales (perfil, addons, biblioteca) y caché de imágenes.
    // RUSTREAM_DATA_DIR permite usar otra carpeta (para pruebas).
    let data_dir = std::env::var_os("RUSTREAM_DATA_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            dirs::data_dir()
                .unwrap_or_else(std::env::temp_dir)
                .join("Rustream")
        });
    let cache_root = dirs::cache_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("Rustream");
    let cache_dir = cache_root.join("images");
    // Con un perfil de prueba, la caché de torrents también queda en esa carpeta.
    let torrent_dir = if std::env::var_os("RUSTREAM_DATA_DIR").is_some() {
        data_dir.join("torrents")
    } else {
        cache_root.join("torrents")
    };
    let settings = std::rc::Rc::new(std::cell::RefCell::new(settings::Settings::load(&{
        std::fs::create_dir_all(&data_dir)?;
        data_dir.clone()
    })));
    DesktopEnv::init(data_dir)?;
    let (runtime, rx) = rustream_env::model::start_runtime()?;

    rustream_player::select_backend()?;
    let app = AppWindow::new()?;
    let player = Player::new()?;
    player.attach(&app)?;

    bridge::start(&app, runtime, rx, cache_dir);
    addons::connect(&app);
    connect_settings(&app, settings.clone());
    links::listen(|link| {
        let _ = slint::invoke_from_event_loop(move || addons::offer_link(&link));
    });
    // En macOS los enlaces no llegan como argumento sino con un evento de Apple.
    #[cfg(target_os = "macos")]
    macos::listen_urls(|link| {
        if links::is_addon_link(&link) {
            let _ = slint::invoke_from_event_loop(move || addons::offer_link(&link));
        }
    });
    if let Some(link) = &link {
        addons::offer_link(link);
    }

    // Reproducción: mpv más el modelo Player de stremio-core (progreso, subtítulos, siguiente).
    // Servidor local de torrents (librqbit), en 127.0.0.1.
    let mut server_config = rustream_server::Config::new(torrent_dir);
    {
        let settings = settings.borrow();
        server_config.cache_limit = settings.cache_limit_gb * 1024 * 1024 * 1024;
        server_config.idle_timeout = std::time::Duration::from_secs(settings.idle_minutes * 60);
    }
    let server = match rustream_server::start(server_config) {
        Ok(server) => {
            eprintln!("[server] escuchando en {}", server.url());
            Some(server)
        }
        Err(error) => {
            eprintln!("[server] no se pudo iniciar el servidor de torrents: {error:#}");
            None
        }
    };
    history::install(&app);
    let _mouse_timer = mouse::install(&app);
    let _playback_timer = playback::init(&app, player.clone(), server, settings.clone());
    // Busca una versión nueva un rato después de abrir (no retrasa el inicio).
    let _update_timer = updates::install(&app, settings.clone());
    app.on_open_url(|url| {
        let _ = addons::open_in_browser(&url);
    });
    app.on_play_stream(|source| {
        if source.playable {
            playback::play(source.index);
        }
    });
    app.on_play_first(|| {
        if let Some(source) = bridge::first_playable() {
            playback::play(source.index);
        }
    });

    let state = app.global::<PlayerState>();
    state.on_start(|| {
        let url = std::env::var("RUSTREAM_VIDEO").unwrap_or_else(|_| TEST_VIDEO.into());
        playback::play_url(&url);
    });

    state.on_toggle_fullscreen({
        let weak = app.as_weak();
        move || {
            if let Some(app) = weak.upgrade() {
                let window = app.window();
                let fullscreen = !window.is_fullscreen();
                window.set_fullscreen(fullscreen);
                app.global::<PlayerState>().set_fullscreen(fullscreen);
            }
        }
    });

    // Solo para desarrollo: RUSTREAM_INSTALL=url instala un addon, RUSTREAM_OPEN=tipo/id abre un detalle (p. ej. series/tt0903747 o series/tt0903747/tt0903747:1:1) y
    // RUSTREAM_SEARCH=texto hace una búsqueda.
    if let Ok(open) = std::env::var("RUSTREAM_OPEN") {
        // tipo/id o tipo/id/video (para abrir un episodio: series/tt0903747/tt0903747:1:1).
        let mut parts = open.splitn(3, '/');
        if let (Some(kind), Some(id)) = (parts.next(), parts.next()) {
            app.set_page(1);
            app.invoke_open_title(Title {
                id: id.into(),
                kind: kind.into(),
                name: id.into(),
                ..Default::default()
            });
            if let Some(video) = parts.next() {
                app.invoke_select_episode(Episode {
                    id: video.into(),
                    ..Default::default()
                });
            }
        }
    } else if let Ok(url) = std::env::var("RUSTREAM_INSTALL") {
        // Instala uno o más addons (separados por espacios) y abre la pantalla de addons.
        app.set_nav(3);
        app.set_page(4);
        for url in url.split_whitespace() {
            app.invoke_install_addon(url.into());
        }
    } else if let Ok(query) = std::env::var("RUSTREAM_SEARCH") {
        app.set_search_query(query.as_str().into());
        app.set_page(3);
        app.invoke_search(query.into());
    }

    // Solo para desarrollo: RUSTREAM_PAGE=2 abre el reproductor con el video de prueba y
    // RUSTREAM_PAGE=7, Descubrir.
    if let Ok(page) = std::env::var("RUSTREAM_PAGE") {
        let page: i32 = page.parse().unwrap_or(0);
        app.set_page(page);
        if page == 2 {
            // mpv necesita el contexto de OpenGL, que existe recién cuando se dibuja la ventana.
            let weak = app.as_weak();
            slint::Timer::single_shot(std::time::Duration::from_millis(800), move || {
                if let Some(app) = weak.upgrade() {
                    app.global::<PlayerState>().invoke_start();
                }
            });
        } else if page == 7 {
            app.set_nav(1);
            app.invoke_open_discover();
        }
    }

    // Solo para desarrollo: RUSTREAM_AUTOPLAY=1 reproduce la primera fuente reproducible del
    // detalle apenas aparece, y RUSTREAM_QUIT_AFTER=segundos cierra la app sola.
    let autoplay = slint::Timer::default();
    if std::env::var_os("RUSTREAM_AUTOPLAY").is_some() {
        let weak = app.as_weak();
        autoplay.start(
            slint::TimerMode::Repeated,
            std::time::Duration::from_millis(500),
            move || {
                let Some(app) = weak.upgrade() else { return };
                if app.get_page() == 1 {
                    if let Some(source) = bridge::first_playable().filter(|s| s.addon != "Tráiler")
                    {
                        app.set_page(2);
                        playback::play(source.index);
                    }
                }
            },
        );
    }
    if let Some(seconds) = std::env::var("RUSTREAM_QUIT_AFTER")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
    {
        slint::Timer::single_shot(std::time::Duration::from_secs(seconds), || {
            let _ = slint::quit_event_loop();
        });
    }

    app.run()?;
    // Guarda el progreso si se cerró la ventana durante la reproducción.
    playback::shutdown();
    std::thread::sleep(std::time::Duration::from_millis(500));
    Ok(())
}

/// Pantalla de ajustes: versión y opción de abrir los enlaces `stremio://`.
fn connect_settings(
    app: &AppWindow,
    settings: std::rc::Rc<std::cell::RefCell<settings::Settings>>,
) {
    app.set_version(env!("CARGO_PKG_VERSION").into());
    app.set_links_supported(links::can_register());
    app.set_stremio_links(settings.borrow().stremio_links);
    let position = |values: &[u64], value: u64| {
        values
            .iter()
            .position(|v| *v == value)
            .map_or(-1, |i| i as i32)
    };
    app.set_cache_size(position(
        &settings::CACHE_SIZES_GB,
        settings.borrow().cache_limit_gb,
    ));
    app.set_idle_time(position(
        &settings::IDLE_MINUTES,
        settings.borrow().idle_minutes,
    ));
    // Tamaño de la caché y cierre de torrents: se guardan y se aplican al volver a abrir la app.
    let save_torrent_setting = {
        let weak = app.as_weak();
        let settings = settings.clone();
        move |change: &dyn Fn(&mut settings::Settings)| {
            let Some(app) = weak.upgrade() else { return };
            let mut settings = settings.borrow_mut();
            change(&mut settings);
            let (message, error) = match settings.save() {
                Ok(()) => (
                    "Guardado. Se aplica la próxima vez que abras Rustream.".to_string(),
                    false,
                ),
                Err(e) => (format!("No se pudo guardar el ajuste: {e}"), true),
            };
            app.set_settings_status(message.into());
            app.set_settings_status_error(error);
        }
    };
    app.on_select_cache_size({
        let save = save_torrent_setting.clone();
        let weak = app.as_weak();
        move |index| {
            let Some(&gb) = settings::CACHE_SIZES_GB.get(index as usize) else {
                return;
            };
            save(&|s| s.cache_limit_gb = gb);
            if let Some(app) = weak.upgrade() {
                app.set_cache_size(index);
            }
        }
    });
    app.on_select_idle_time({
        let save = save_torrent_setting;
        let weak = app.as_weak();
        move |index| {
            let Some(&minutes) = settings::IDLE_MINUTES.get(index as usize) else {
                return;
            };
            save(&|s| s.idle_minutes = minutes);
            if let Some(app) = weak.upgrade() {
                app.set_idle_time(index);
            }
        }
    });
    let weak = app.as_weak();
    app.on_set_stremio_links(move |enable| {
        let Some(app) = weak.upgrade() else { return };
        let mut settings = settings.borrow_mut();
        let result = if enable {
            links::register_stremio().map(|previous| {
                settings.previous_stremio_handler = previous;
                "Listo: los enlaces stremio:// ahora abren Rustream Player."
            })
        } else {
            links::unregister_stremio(settings.previous_stremio_handler.as_deref()).map(|()| {
                settings.previous_stremio_handler = None;
                "Listo: se restauró el programa anterior para los enlaces stremio://."
            })
        };
        match result {
            Ok(message) => {
                settings.stremio_links = enable;
                let message = match settings.save() {
                    Ok(()) => message.to_string(),
                    Err(e) => format!("{message} (No se pudo guardar el ajuste: {e})"),
                };
                app.set_stremio_links(enable);
                app.set_settings_status(message.into());
                app.set_settings_status_error(false);
            }
            Err(e) => {
                app.set_settings_status(format!("No se pudo cambiar la opción: {e}").into());
                app.set_settings_status_error(true);
            }
        }
    });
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
