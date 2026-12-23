//! Ajustes → Interfaz (zoom) y Reproductor (idiomas preferidos y estilo de los subtítulos).

use std::cell::RefCell;
use std::rc::Rc;

use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use crate::i18n::{tr, trf};
use crate::settings::{
    Settings, DOWNLOAD_LIMITS, LIBRARY_SORTS, SUBTITLES_OFF, SUB_BACKGROUNDS, SUB_COLORS,
    UPLOAD_LIMITS, WATCHED_PERCENTS,
};
use crate::{bridge, calendar, playback, zoom, AppWindow};

/// Tamaños de subtítulos que se ofrecen (1 = normal).
const SUB_SIZES: [f64; 6] = [0.7, 0.85, 1.0, 1.15, 1.3, 1.5];

/// Idiomas ordenados por el nombre que se muestra (cambia con el idioma de la interfaz).
fn sorted_languages() -> Vec<&'static str> {
    let mut keys = playback::language_keys();
    keys.sort_by_key(|key| tr(key).to_lowercase());
    keys
}

fn model(items: Vec<String>) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(
        items
            .into_iter()
            .map(SharedString::from)
            .collect::<Vec<_>>(),
    ))
}

/// La posición del valor más cercano.
fn nearest(values: &[f64], value: f64) -> i32 {
    values
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| (*a - value).abs().total_cmp(&(*b - value).abs()))
        .map_or(0, |(i, _)| i as i32)
}

/// "500 KB/s", "5 MB/s" o "No limit".
fn limit_label(kb: u32) -> String {
    match kb {
        0 => tr("No limit").to_string(),
        kb if kb < 1000 => format!("{kb} KB/s"),
        kb => format!("{} MB/s", kb / 1000),
    }
}

/// Muestra un mensaje al lado de la opción que lo generó (`at`: el nombre que usa
/// `settings.slint`). Reemplaza al anterior.
pub fn status(app: &AppWindow, at: &str, message: &str, error: bool) {
    app.set_settings_status_at(at.into());
    app.set_settings_status(message.into());
    app.set_settings_status_error(error);
}

/// Llena las opciones (traducidas) y lo elegido. Se llama al abrir y al cambiar de idioma.
pub fn show(app: &AppWindow, settings: &Settings) {
    app.set_zoom(nearest(&zoom::LEVELS, settings.zoom));
    app.set_auto_next(settings.auto_next);
    app.set_fill_screen(settings.fill_screen);
    app.set_episode_notices(settings.episode_notices);
    app.set_night_mode(settings.night_mode);
    let limits = |choices: &[u32]| model(choices.iter().map(|kb| limit_label(*kb)).collect());
    let chosen = |choices: &[u32], kb| choices.iter().position(|c| *c == kb).unwrap_or(0) as i32;
    app.set_download_limit_options(limits(&DOWNLOAD_LIMITS));
    app.set_download_limit_index(chosen(&DOWNLOAD_LIMITS, settings.download_limit));
    app.set_upload_limit_options(limits(&UPLOAD_LIMITS));
    app.set_upload_limit_index(chosen(&UPLOAD_LIMITS, settings.upload_limit));
    calendar::set_notices(settings.episode_notices);

    app.set_library_sorts(model(
        LIBRARY_SORTS
            .iter()
            .map(|(_, name)| tr(name).to_string())
            .collect(),
    ));
    app.set_library_sort(
        LIBRARY_SORTS
            .iter()
            .position(|(key, _)| *key == settings.library_sort)
            .unwrap_or(0) as i32,
    );
    app.set_library_unwatched(settings.library_unwatched);
    bridge::library_options(&settings.library_sort, settings.library_unwatched);

    let languages = sorted_languages();
    let names = || languages.iter().map(|key| tr(key).to_string());

    let mut subs = vec![
        tr("Same as the interface").to_string(),
        tr("Off").to_string(),
    ];
    subs.extend(names());
    app.set_sub_language_options(model(subs));
    app.set_sub_language_index(match settings.subtitle_language.as_deref() {
        None => 0,
        Some(SUBTITLES_OFF) => 1,
        Some(saved) => playback::saved_language_key(saved)
            .and_then(|key| languages.iter().position(|k| *k == key))
            .map_or(0, |i| i as i32 + 2),
    });

    let mut audio = vec![tr("Original (the file's default)").to_string()];
    audio.extend(names());
    app.set_audio_language_options(model(audio));
    app.set_audio_language_index(
        settings
            .audio_language
            .as_deref()
            .and_then(playback::saved_language_key)
            .and_then(|key| languages.iter().position(|k| *k == key))
            .map_or(0, |i| i as i32 + 1),
    );

    app.set_sub_size_options(model(
        SUB_SIZES
            .iter()
            .map(|s| format!("{} %", (s * 100.0).round()))
            .collect(),
    ));
    app.set_sub_size_index(nearest(&SUB_SIZES, settings.subtitle_scale));
    app.set_sub_color_options(model(
        SUB_COLORS
            .iter()
            .map(|(_, n, _)| tr(n).to_string())
            .collect(),
    ));
    app.set_sub_color_index(
        SUB_COLORS
            .iter()
            .position(|(key, ..)| *key == settings.subtitle_color)
            .unwrap_or(0) as i32,
    );
    app.set_sub_background_options(model(
        SUB_BACKGROUNDS
            .iter()
            .map(|(_, n)| tr(n).to_string())
            .collect(),
    ));
    app.set_sub_background_index(
        SUB_BACKGROUNDS
            .iter()
            .position(|(key, _)| *key == settings.subtitle_background)
            .unwrap_or(0) as i32,
    );
    app.set_watched_percent_options(model(
        WATCHED_PERCENTS.iter().map(|p| format!("{p} %")).collect(),
    ));
    app.set_watched_percent_index(
        WATCHED_PERCENTS
            .iter()
            .position(|p| *p == settings.watched_percent)
            .unwrap_or(0) as i32,
    );
}

pub fn connect(app: &AppWindow, settings: Rc<RefCell<Settings>>) {
    zoom::set(app, settings.borrow().zoom);
    show(app, &settings.borrow());

    // Guarda un cambio, lo aplica al reproductor y vuelve a mostrar las opciones.
    let change = {
        let weak = app.as_weak();
        let settings = settings.clone();
        move |at: &str, edit: &dyn Fn(&mut Settings)| {
            let Some(app) = weak.upgrade() else { return };
            let result = {
                let mut settings = settings.borrow_mut();
                edit(&mut settings);
                settings.save()
            };
            let (message, error) = match result {
                Ok(()) => (String::new(), false),
                Err(e) => (trf("Couldn't save the setting: {}", &[&e]), true),
            };
            status(&app, at, &message, error);
            show(&app, &settings.borrow());
            playback::settings_changed();
        }
    };

    app.on_select_zoom({
        let change = change.clone();
        let weak = app.as_weak();
        move |index| {
            let Some(&level) = zoom::LEVELS.get(index as usize) else {
                return;
            };
            change("zoom", &|s| s.zoom = level);
            if let Some(app) = weak.upgrade() {
                zoom::set(&app, level);
            }
        }
    });
    // Interruptores: el nombre lo manda `settings.slint`.
    app.on_set_option({
        let change = change.clone();
        move |name, on| match name.as_str() {
            "auto-next" => change("player", &|s| s.auto_next = on),
            "fill-screen" => change("player", &|s| s.fill_screen = on),
            "night-mode" => change("player", &|s| s.night_mode = on),
            "episode-notices" => change("notices", &|s| s.episode_notices = on),
            _ => {}
        }
    });
    app.on_select_download_limit({
        let change = change.clone();
        move |index| {
            if let Some(&kb) = DOWNLOAD_LIMITS.get(index as usize) {
                change("limits", &|s| s.download_limit = kb);
            }
        }
    });
    app.on_select_upload_limit({
        let change = change.clone();
        move |index| {
            if let Some(&kb) = UPLOAD_LIMITS.get(index as usize) {
                change("limits", &|s| s.upload_limit = kb);
            }
        }
    });
    app.on_select_library_sort({
        let change = change.clone();
        move |index| {
            if let Some((key, _)) = LIBRARY_SORTS.get(index as usize) {
                change("library", &|s| s.library_sort = key.to_string());
            }
        }
    });
    app.on_toggle_library_unwatched({
        let change = change.clone();
        move || {
            change("library", &|s| s.library_unwatched = !s.library_unwatched);
            // Para saber qué series tienen episodios sin ver hacen falta sus fichas.
            calendar::fetch();
        }
    });
    app.on_select_sub_language({
        let change = change.clone();
        move |index| {
            let value = match index {
                0 => None,
                1 => Some(SUBTITLES_OFF.to_string()),
                i => sorted_languages()
                    .get(i as usize - 2)
                    .map(|key| key.to_string()),
            };
            change("player", &|s| s.subtitle_language = value.clone());
        }
    });
    app.on_select_audio_language({
        let change = change.clone();
        move |index| {
            let value = (index > 0)
                .then(|| sorted_languages().get(index as usize - 1).copied())
                .flatten()
                .map(str::to_string);
            change("player", &|s| s.audio_language = value.clone());
        }
    });
    app.on_select_sub_size({
        let change = change.clone();
        move |index| {
            if let Some(&size) = SUB_SIZES.get(index as usize) {
                change("player", &|s| s.subtitle_scale = size);
            }
        }
    });
    app.on_select_sub_color({
        let change = change.clone();
        move |index| {
            if let Some((key, ..)) = SUB_COLORS.get(index as usize) {
                change("player", &|s| s.subtitle_color = key.to_string());
            }
        }
    });
    app.on_select_sub_background({
        let change = change.clone();
        move |index| {
            if let Some((key, _)) = SUB_BACKGROUNDS.get(index as usize) {
                change("player", &|s| s.subtitle_background = key.to_string());
            }
        }
    });
    app.on_select_watched_percent(move |index| {
        if let Some(&percent) = WATCHED_PERCENTS.get(index as usize) {
            change("player", &|s| s.watched_percent = percent);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearest_value() {
        assert_eq!(nearest(&SUB_SIZES, 1.0), 2);
        assert_eq!(nearest(&SUB_SIZES, 1.2), 3);
        assert_eq!(nearest(&zoom::LEVELS, 3.0), 4);
        assert_eq!(limit_label(250), "250 KB/s");
        assert_eq!(limit_label(5_000), "5 MB/s");
    }
}
