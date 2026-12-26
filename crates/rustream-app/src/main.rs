#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod addons;
mod awake;
mod backup;
mod bridge;
mod calendar;
mod cast;
mod downloads;
mod embedded_subs;
mod flags;
mod history;
mod i18n;
mod image_cache;
mod images;
mod links;
#[cfg(target_os = "macos")]
mod macos;
mod media_keys;
mod mouse;
mod next_source;
mod open_link;
mod playback;
mod preload;
mod related;
mod scroll_memory;
mod settings;
mod settings_page;
mod streams;
mod suggest;
mod title_prefs;
mod updates;
mod web;
mod web_api;
mod web_auth;
mod window_size;
mod zoom;

use rustream_env::DesktopEnv;
use rustream_player::Player;
use slint::ComponentHandle;

use crate::i18n::{tr, trf};

slint::include_modules!();

/// Video de prueba de la Fase 1 (tráiler de Sintel, Blender Foundation, CC BY 3.0).
/// Se puede cambiar con la variable de entorno `RUSTREAM_VIDEO` (URL o archivo local).
const TEST_VIDEO: &str = "https://download.blender.org/durian/trailer/sintel_trailer-720p.mp4";

/// Pone la ventana al frente (por ejemplo, al abrir la app cuando ya estaba abierta).
fn bring_to_front(app: &AppWindow) {
    use slint::winit_030::WinitWindowAccessor;
    app.window().with_winit_window(|window| {
        window.set_minimized(false);
        window.focus_window();
    });
}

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
    let default_torrent_dir = if std::env::var_os("RUSTREAM_DATA_DIR").is_some() {
        data_dir.join("torrents")
    } else {
        cache_root.join("torrents")
    };
    let catalog_dir = if std::env::var_os("RUSTREAM_DATA_DIR").is_some() {
        data_dir.join("catalogs")
    } else {
        cache_root.join("catalogs")
    };
    std::fs::create_dir_all(&data_dir)?;
    // Una sola copia abierta por carpeta de datos: si ya hay una, se pone al frente.
    let listener = match links::claim(&data_dir) {
        links::Instance::First(listener) => Some(listener),
        links::Instance::Other => None,
        links::Instance::AlreadyRunning => return Ok(()),
    };
    // Una copia de seguridad que se eligió restaurar se aplica antes de leer nada.
    backup::apply_pending(&data_dir);
    let settings = std::rc::Rc::new(std::cell::RefCell::new(settings::Settings::load(&data_dir)));
    // La carpeta elegida en Ajustes, si sigue existiendo (por ejemplo, un disco desconectado).
    let torrent_dir = settings
        .borrow()
        .torrent_dir
        .clone()
        .filter(|dir| dir.is_dir())
        .unwrap_or_else(|| default_torrent_dir.clone());
    // Lo que se eligió hacer con la carpeta anterior, si la nueva es la que se va a usar (y no un
    // disco que hoy no está conectado).
    let old_cache = settings.borrow().old_cache.clone().filter(|(old, _)| {
        let chosen = settings.borrow().torrent_dir.clone();
        *old != torrent_dir && chosen.unwrap_or_else(|| default_torrent_dir.clone()) == torrent_dir
    });
    let moving_from = old_cache.as_ref().map(|(old, _)| old.clone());
    let away = settings.borrow().torrent_dir.is_some()
        && settings.borrow().torrent_dir.as_ref() != Some(&torrent_dir);
    preload::init(
        &data_dir,
        &torrent_dir,
        moving_from.clone(),
        away,
        settings.clone(),
    );
    // "Vaciar la caché al cerrar" también vacía al abrir, por si la app se cerró de golpe. Lo que
    // se pidió descargar se conserva.
    if settings.borrow().clear_cache_on_exit {
        rustream_server::clear_cache_dir_except(&torrent_dir, &preload::hashes());
    }
    title_prefs::init(&data_dir);
    addons::init(&data_dir);
    downloads::init(data_dir.clone(), torrent_dir.clone(), moving_from, away);
    DesktopEnv::init(data_dir.clone(), catalog_dir)?;
    let (runtime, rx) = rustream_env::model::start_runtime()?;

    rustream_player::select_backend()?;
    let app = AppWindow::new()?;
    // El idioma se elige después de crear la ventana (Slint lo pide así).
    i18n::apply(&settings.borrow().language);
    let player = Player::new()?;
    player.attach(&app)?;

    let damaged = DesktopEnv::recovered();
    if damaged.contains(&rustream_env::Recovered::Lost) {
        app.set_data_notice(tr("Some saved data was damaged and couldn't be recovered, so part of it starts empty. If you have a backup, you can restore it in Settings.").into());
    } else if !damaged.is_empty() {
        app.set_data_notice(tr("Some saved data was damaged. It was recovered from an automatic copy, so your latest changes may be missing.").into());
    }

    bridge::start(&app, runtime, rx, cache_dir);
    addons::connect(&app);
    calendar::connect(&app);
    suggest::connect(&app);
    backup::connect(&app);
    connect_settings(&app, settings.clone());
    connect_cache_settings(&app, settings.clone(), default_torrent_dir);
    settings_page::connect(&app, settings.clone());
    if let Some(listener) = listener {
        let weak = app.as_weak();
        links::listen(
            listener,
            &data_dir,
            |link| {
                let _ = slint::invoke_from_event_loop(move || addons::offer_link(&link));
            },
            move || {
                let _ = weak.upgrade_in_event_loop(|app| bring_to_front(&app));
            },
        );
    }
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
    let mut server_config = rustream_server::Config::new(torrent_dir.clone());
    {
        let settings = settings.borrow();
        server_config.keep = preload::hashes();
        server_config.cache_limit = settings.cache_limit_gb * 1024 * 1024 * 1024;
        server_config.download_limit = settings::limit_bytes(settings.download_limit);
        server_config.upload_limit = settings::limit_bytes(settings.upload_limit);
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
    if let Some((old, action)) = old_cache {
        finish_cache_change(old, action, torrent_dir.clone());
    }
    history::install(&app);
    scroll_memory::connect(&app);
    mouse::install(&app);
    web::init(&app, server.as_ref().map(|s| s.hls()), &data_dir);
    let _playback_timer = playback::init(&app, player.clone(), server, settings.clone());
    preload::resume();
    // Busca una versión nueva un rato después de abrir (no retrasa el inicio).
    let _update_timer = updates::install(&app, settings.clone());
    app.on_open_url(|url| {
        let _ = addons::open_in_browser(&url);
    });
    app.on_download_stream(|source| preload::download(source.index));
    app.on_stop_download(|source| preload::stop(&source.download_key));
    app.on_delete_download(|source| preload::delete(&source.download_key));
    app.on_delete_all_downloads(preload::delete_all);
    app.on_play_stream(|source| {
        if source.playable {
            playback::play(source.index);
        }
    });
    // Un enlace pegado (magnet, infoHash o URL de video) se reproduce sin pasar por un addon.
    let play_link = {
        let weak = app.as_weak();
        move |link: open_link::Link| {
            let Some(app) = weak.upgrade() else { return };
            // Un `.torrent` se guarda en la caché y sigue como un torrent cualquiera.
            let (link, error) = match link {
                open_link::Link::File(path) if open_link::is_torrent_file(&path) => {
                    match playback::read_torrent_file(&path) {
                        Ok(link) => (link, None),
                        Err(error) => (open_link::Link::File(path), Some(error)),
                    }
                }
                link => (link, None),
            };
            app.set_link_item(Title {
                name: link.title().into(),
                ..Default::default()
            });
            app.set_playing_link(true);
            let page = app.get_page();
            app.set_player_return_page(if page == 2 { 0 } else { page });
            match error {
                Some(error) => playback::show_error(error),
                None => playback::play_url(&link.play_url()),
            }
        }
    };
    app.on_open_link({
        let play_link = play_link.clone();
        move |text| {
            let link = open_link::parse(&text);
            let found = link.is_some();
            link.into_iter().for_each(&play_link);
            found
        }
    });
    app.on_open_file({
        let play_link = play_link.clone();
        move || {
            let file = rfd::FileDialog::new()
                .set_title(tr("Open a video or a torrent"))
                .add_filter(tr("Videos and torrents"), &open_link::file_extensions())
                .pick_file();
            if let Some(path) = file {
                play_link(open_link::Link::File(path));
            }
        }
    });
    // Un archivo que se soltó sobre la ventana: un video se abre; unos subtítulos se cargan en lo
    // que se está viendo.
    app.on_drop_file({
        let weak = app.as_weak();
        move |path| {
            let path = std::path::PathBuf::from(path.as_str());
            if !path.is_file() {
                return;
            }
            let watching = weak.upgrade().is_some_and(|app| app.get_page() == 2);
            if watching && open_link::is_subtitle(&path) {
                playback::add_subtitle_file(&path);
            } else if open_link::is_video(&path) || open_link::is_torrent_file(&path) {
                play_link(open_link::Link::File(path));
            }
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

    // Solo para desarrollo: RUSTREAM_PAGE=2 abre el reproductor con el video de prueba,
    // RUSTREAM_PAGE=7, Descubrir, RUSTREAM_PAGE=9, el calendario, y otro número, esa pantalla.
    if let Ok(page) = std::env::var("RUSTREAM_PAGE") {
        let page: i32 = page.parse().unwrap_or(0);
        app.set_page(page);
        // Que la barra lateral marque la pantalla abierta (4: Addons, 5: Ajustes, 6: Biblioteca).
        match page {
            4 => app.set_nav(3),
            5 => app.set_nav(4),
            6 => app.set_nav(2),
            _ => {}
        }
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
        } else if page == calendar::PAGE {
            app.set_nav(5);
            app.invoke_open_calendar();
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
                    if let Some(source) =
                        bridge::first_playable().filter(|s| s.addon != i18n::tr("Trailer"))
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

    // Tamaño de la ventana: el último o, la primera vez, según el monitor.
    window_size::init(&app, settings.clone());

    app.run()?;
    // Guarda el progreso si se cerró la ventana durante la reproducción.
    playback::shutdown();
    if settings.borrow().clear_cache_on_exit {
        rustream_server::clear_cache_dir_except(&torrent_dir, &preload::hashes());
    }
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
    app.set_language(
        i18n::CHOICES
            .iter()
            .position(|c| *c == settings.borrow().language)
            .unwrap_or(0) as i32,
    );
    app.on_select_language({
        let weak = app.as_weak();
        let settings = settings.clone();
        move |index| {
            let Some(app) = weak.upgrade() else { return };
            let Some(choice) = i18n::CHOICES.get(index as usize) else {
                return;
            };
            let mut settings = settings.borrow_mut();
            settings.language = choice.to_string();
            i18n::apply(choice);
            app.set_language(index);
            let (message, error) = match settings.save() {
                Ok(()) => (String::new(), false),
                Err(e) => (trf("Couldn't save the setting: {}", &[&e]), true),
            };
            settings_page::status(&app, "language", &message, error);
            app.invoke_refresh_cache_usage();
            settings_page::show(&app, &settings);
            bridge::language_changed();
        }
    });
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
        move |at: &str, change: &dyn Fn(&mut settings::Settings)| {
            let Some(app) = weak.upgrade() else { return };
            let mut settings = settings.borrow_mut();
            change(&mut settings);
            let (message, error) = match settings.save() {
                Ok(()) => (
                    tr("Saved. It takes effect the next time you open Rustream.").to_string(),
                    false,
                ),
                Err(e) => (trf("Couldn't save the setting: {}", &[&e]), true),
            };
            settings_page::status(&app, at, &message, error);
        }
    };
    app.on_select_cache_size({
        let save = save_torrent_setting.clone();
        let weak = app.as_weak();
        move |index| {
            let Some(&gb) = settings::CACHE_SIZES_GB.get(index as usize) else {
                return;
            };
            save("cache-size", &|s| s.cache_limit_gb = gb);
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
            save("idle-time", &|s| s.idle_minutes = minutes);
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
                tr("Done: stremio:// links now open Rustream Player.")
            })
        } else {
            links::unregister_stremio(settings.previous_stremio_handler.as_deref()).map(|()| {
                settings.previous_stremio_handler = None;
                tr("Done: the previous app for stremio:// links was restored.")
            })
        };
        match result {
            Ok(message) => {
                settings.stremio_links = enable;
                let message = match settings.save() {
                    Ok(()) => message.to_string(),
                    Err(e) => format!(
                        "{message} ({})",
                        trf("Couldn't save the setting: {}", &[&e])
                    ),
                };
                app.set_stremio_links(enable);
                settings_page::status(&app, "links", &message, false);
            }
            Err(e) => {
                let message = trf("Couldn't change the option: {}", &[&e]);
                settings_page::status(&app, "links", &message, true);
            }
        }
    });
}

/// Ajustes de la caché de torrents: carpeta, espacio usado, liberar y vaciar al cerrar.
fn connect_cache_settings(
    app: &AppWindow,
    settings: std::rc::Rc<std::cell::RefCell<settings::Settings>>,
    default_dir: std::path::PathBuf,
) {
    let show_dir = {
        let weak = app.as_weak();
        let settings = settings.clone();
        let default_dir = default_dir.clone();
        move || {
            let Some(app) = weak.upgrade() else { return };
            let chosen = settings.borrow().torrent_dir.clone();
            let dir = chosen.clone().unwrap_or_else(|| default_dir.clone());
            app.set_cache_dir(dir.to_string_lossy().into_owned().into());
            app.set_cache_dir_custom(chosen.is_some());
        }
    };
    show_dir();
    app.set_clear_on_exit(settings.borrow().clear_cache_on_exit);

    let status = {
        let weak = app.as_weak();
        move |at: &str, message: String, error: bool| {
            if let Some(app) = weak.upgrade() {
                settings_page::status(&app, at, &message, error);
            }
        }
    };

    // Espacio usado: se calcula en otro hilo cada vez que se abre Ajustes.
    let refresh_usage = {
        let weak = app.as_weak();
        move || {
            if let Some(app) = weak.upgrade() {
                preload::show_usage(&app);
            }
            let Some(dir) = playback::torrent_cache_dir() else {
                if let Some(app) = weak.upgrade() {
                    app.set_cache_usage(tr("The torrent server isn't running.").into());
                }
                return;
            };
            let weak = weak.clone();
            std::thread::spawn(move || {
                let used = rustream_server::cache_usage(&dir);
                let _ = weak.upgrade_in_event_loop(move |app| {
                    let text = if used == 0 {
                        tr("The cache is empty.").to_string()
                    } else {
                        trf("{} in stored torrents.", &[&streams::format_size(used)])
                    };
                    app.set_cache_usage(text.into());
                });
            });
        }
    };
    refresh_usage();
    app.on_refresh_cache_usage(refresh_usage.clone());

    // Después de cambiar la carpeta: si la que está en uso tiene torrents, qué hacer con ellos.
    let offer_old = {
        let weak = app.as_weak();
        let settings = settings.clone();
        let default_dir = default_dir.clone();
        move || {
            let (Some(app), Some(in_use)) = (weak.upgrade(), playback::torrent_cache_dir()) else {
                return;
            };
            let mut settings = settings.borrow_mut();
            let chosen = settings.torrent_dir.as_ref().unwrap_or(&default_dir);
            if *chosen == in_use {
                // Se volvió a la carpeta de antes: no queda nada por hacer.
                if settings.old_cache.take().is_some() {
                    let _ = settings.save();
                }
                app.set_old_cache_usage("".into());
                app.set_old_cache_choice(0);
                app.set_old_cache_downloads(0);
                return;
            }
            // Aunque no se elija nada, lo que se pidió descargar pasa a la carpeta nueva.
            if settings
                .old_cache
                .as_ref()
                .is_none_or(|(old, _)| *old != in_use)
            {
                settings.old_cache = Some((in_use.clone(), settings::OldCache::Leave));
                let _ = settings.save();
                app.set_old_cache_choice(0);
            }
            let (count, _) = preload::usage();
            // Las descargas pasan siempre a la carpeta nueva: acá se cuenta solo lo demás.
            let kept = preload::hashes();
            app.set_old_cache_downloads(count as i32);
            let weak = weak.clone();
            std::thread::spawn(move || {
                let used = rustream_server::cache_usage_except(&in_use, &kept);
                let _ = weak.upgrade_in_event_loop(move |app| {
                    // Menos de 1 MB es lo que ocupan las carpetas: no hay nada que preguntar.
                    let text = if used < 1 << 20 {
                        String::new()
                    } else {
                        streams::format_size(used)
                    };
                    app.set_old_cache_usage(text.into());
                });
            });
        }
    };

    app.on_clear_cache({
        let weak = app.as_weak();
        let status = status.clone();
        move || {
            let Some(app) = weak.upgrade() else { return };
            app.set_cache_clearing(true);
            let weak_done = weak.clone();
            let refresh_usage = refresh_usage.clone();
            let started = playback::clear_torrent_cache(move |freed| {
                let _ = weak_done.upgrade_in_event_loop(move |app| {
                    app.set_cache_clearing(false);
                    let message = if freed == 0 {
                        tr("There was nothing to delete.").to_string()
                    } else {
                        trf("Freed {}.", &[&streams::format_size(freed)])
                    };
                    settings_page::status(&app, "cache-usage", &message, false);
                    downloads::forget_missing();
                    bridge::schedule_refresh();
                    refresh_usage();
                });
            });
            if !started {
                app.set_cache_clearing(false);
                let message = tr("The torrent server isn't running.");
                status("cache-usage", message.into(), true);
            }
        }
    });

    let save = {
        let settings = settings.clone();
        let status = status.clone();
        move |at: &str, change: &dyn Fn(&mut settings::Settings), message: &str| {
            let mut settings = settings.borrow_mut();
            change(&mut settings);
            match settings.save() {
                Ok(()) => status(at, message.to_string(), false),
                Err(e) => status(at, trf("Couldn't save the setting: {}", &[&e]), true),
            }
        }
    };

    app.on_set_clear_on_exit({
        let weak = app.as_weak();
        let save = save.clone();
        move |on| {
            let message = if on {
                tr("Done: the torrent cache will be emptied when Rustream closes.")
            } else {
                tr("Done: the torrent cache is kept when Rustream closes.")
            };
            save("clear-on-exit", &|s| s.clear_cache_on_exit = on, message);
            if let Some(app) = weak.upgrade() {
                app.set_clear_on_exit(on);
            }
        }
    });

    app.on_choose_cache_dir({
        let save = save.clone();
        let show_dir = show_dir.clone();
        let default_dir = default_dir.clone();
        let offer_old = offer_old.clone();
        let settings = settings.clone();
        move || {
            let current = settings.borrow().torrent_dir.clone();
            let start = current.unwrap_or_else(|| default_dir.clone());
            let Some(dir) = rfd::FileDialog::new()
                .set_title(tr("Folder for the torrent cache"))
                .set_directory(start.parent().unwrap_or(&start))
                .pick_folder()
            else {
                return;
            };
            let chosen = (dir != default_dir).then_some(dir);
            save(
                "cache-dir",
                &|s| s.torrent_dir = chosen.clone(),
                tr("Saved. The new folder is used the next time you open Rustream."),
            );
            show_dir();
            offer_old();
        }
    });

    app.on_reset_cache_dir({
        let save = save.clone();
        let offer_old = offer_old.clone();
        move || {
            save(
                "cache-dir",
                &|s| s.torrent_dir = None,
                tr("Saved. The default folder is used again the next time you open Rustream."),
            );
            show_dir();
            offer_old();
        }
    });

    // Se hace al volver a abrir: hasta entonces el servidor sigue usando la carpeta anterior.
    app.on_choose_old_cache({
        let weak = app.as_weak();
        move |choice| {
            let (Some(app), Some(old)) = (weak.upgrade(), playback::torrent_cache_dir()) else {
                return;
            };
            let (action, message) = match choice {
                1 => (
                    settings::OldCache::Move,
                    tr("Saved. They'll be moved the next time you open Rustream."),
                ),
                2 => (
                    settings::OldCache::Delete,
                    tr("Saved. They'll be deleted the next time you open Rustream."),
                ),
                _ => (
                    settings::OldCache::Leave,
                    tr("Saved. They'll stay in the previous folder."),
                ),
            };
            save(
                "cache-dir",
                &|s| s.old_cache = Some((old.clone(), action)),
                message,
            );
            app.set_old_cache_choice(choice);
        }
    });
}

/// Mueve o borra los torrents de la carpeta anterior de la caché, según lo que se eligió en
/// Ajustes. Lo que se pidió descargar pasa siempre a la nueva: solo se borra si se pide.
/// Corre en otro hilo: entre discos puede tardar. Si se corta, sigue la próxima vez.
fn finish_cache_change(
    old: std::path::PathBuf,
    action: settings::OldCache,
    new: std::path::PathBuf,
) {
    let keep = preload::hashes();
    std::thread::spawn(move || {
        let result = match action {
            settings::OldCache::Leave => rustream_server::move_cached_torrents(&old, &new, &keep),
            settings::OldCache::Move => rustream_server::move_cache_dir(&old, &new),
            settings::OldCache::Delete => rustream_server::move_cached_torrents(&old, &new, &keep)
                .map(|()| rustream_server::clear_cache_dir(&old))
                .map(|_| ()),
        };
        match result {
            Ok(()) => {
                let _ = slint::invoke_from_event_loop(playback::old_cache_done);
            }
            Err(error) => eprintln!("[cache] no se pudo pasar la caché anterior: {error}"),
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
