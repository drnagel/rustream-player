//! Copia de seguridad: un solo archivo JSON con la biblioteca, el progreso, los complementos y los
//! ajustes. Todo eso se guarda solo en esta computadora, así que es la forma de pasarlo a otra.
//!
//! Restaurar no toca nada mientras la app está abierta (stremio-core pisaría los archivos): la
//! copia queda en `PENDING` y se aplica al volver a abrir, antes de leer los datos. Lo que había
//! se guarda en la carpeta `PREVIOUS`, por si hay que volver atrás.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use rustream_env::stremio_core::constants::{
    CONTENT_SETTINGS_STORAGE_KEY, DISMISSED_EVENTS_STORAGE_KEY, LIBRARY_RECENT_STORAGE_KEY,
    LIBRARY_STORAGE_KEY, NOTIFICATIONS_STORAGE_KEY, PROFILE_STORAGE_KEY, SCHEMA_VERSION,
    SCHEMA_VERSION_STORAGE_KEY, SEARCH_HISTORY_STORAGE_KEY, STREAMING_SERVER_URLS_STORAGE_KEY,
    STREAMS_STORAGE_KEY, STREAM_PRESETS_STORAGE_KEY,
};
use rustream_env::stremio_core::types::library::LibraryBucket;
use rustream_env::stremio_core::types::profile::Profile;
use rustream_env::DesktopEnv;
use serde_json::{json, Map, Value};
use slint::ComponentHandle;

use crate::i18n::{tr, trf};
use crate::settings_page::status;
use crate::AppWindow;

const FORMAT: u64 = 1;
const SETTINGS_FILE: &str = "rustream-settings.json";
const PENDING: &str = "rustream-restore.json";
const PREVIOUS: &str = "before-restore";

/// Lo que se guarda: un archivo por clave en la carpeta de datos.
const KEYS: [&str; 14] = [
    SCHEMA_VERSION_STORAGE_KEY,
    PROFILE_STORAGE_KEY,
    LIBRARY_STORAGE_KEY,
    LIBRARY_RECENT_STORAGE_KEY,
    STREAMS_STORAGE_KEY,
    SEARCH_HISTORY_STORAGE_KEY,
    STREAMING_SERVER_URLS_STORAGE_KEY,
    NOTIFICATIONS_STORAGE_KEY,
    DISMISSED_EVENTS_STORAGE_KEY,
    CONTENT_SETTINGS_STORAGE_KEY,
    STREAM_PRESETS_STORAGE_KEY,
    "rustream_addons_cleanup",
    crate::title_prefs::KEY,
    crate::addons::KEY,
];
/// Ajustes que son de cada computadora: no viajan en la copia.
const LOCAL_SETTINGS: [&str; 7] = [
    "stremioLinks",
    "previousStremioHandler",
    "torrentDir",
    "oldTorrentDir",
    "oldTorrentDirAction",
    "lastWindowSize",
    "lastWindowMaximized",
];

thread_local! {
    /// La copia elegida, a la espera de que se confirme.
    static CHOSEN: RefCell<Option<Value>> = const { RefCell::new(None) };
}

fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

/// Arma la copia con lo que hay en la carpeta de datos.
fn collect(dir: &Path) -> Value {
    let data: Map<String, Value> = KEYS
        .iter()
        .filter_map(|key| {
            Some((
                key.to_string(),
                read_json(&dir.join(format!("{key}.json")))?,
            ))
        })
        .collect();
    let mut settings = read_json(&dir.join(SETTINGS_FILE)).unwrap_or_else(|| json!({}));
    if let Some(settings) = settings.as_object_mut() {
        settings.retain(|key, _| !LOCAL_SETTINGS.contains(&key.as_str()));
    }
    json!({
        "rustreamBackup": FORMAT,
        "app": env!("CARGO_PKG_VERSION"),
        "created": chrono::Utc::now().to_rfc3339(),
        "data": data,
        "settings": settings,
    })
}

/// Qué trae una copia: títulos de la biblioteca y complementos.
#[derive(Debug, PartialEq)]
struct Contents {
    titles: usize,
    addons: usize,
}

/// Revisa que la copia sirva antes de ofrecer restaurarla: los datos se tienen que poder leer
/// (si no, la app abriría vacía).
fn check(backup: &Value) -> Result<Contents, String> {
    let invalid = || tr("That file isn't a Rustream backup.").to_string();
    let format = backup["rustreamBackup"].as_u64().ok_or_else(invalid)?;
    let data = backup["data"].as_object().ok_or_else(invalid)?;
    let schema = data
        .get(SCHEMA_VERSION_STORAGE_KEY)
        .and_then(Value::as_u64)
        .ok_or_else(invalid)?;
    if format > FORMAT || schema > u64::from(SCHEMA_VERSION) {
        return Err(
            tr("This backup is from a newer version of Rustream. Update the app first.").into(),
        );
    }
    let addons = match data.get(PROFILE_STORAGE_KEY) {
        Some(profile) if schema == u64::from(SCHEMA_VERSION) => {
            serde_json::from_value::<Profile>(profile.clone())
                .map_err(|_| invalid())?
                .addons
                .len()
        }
        // De una versión anterior: la convierte stremio-core al abrir.
        Some(profile) => profile["addons"].as_array().map_or(0, Vec::len),
        None => 0,
    };
    // Los deshabilitados se guardan aparte.
    let disabled = data.get(crate::addons::KEY).map(|a| &a["disabled"]);
    let addons = addons + disabled.and_then(Value::as_array).map_or(0, Vec::len);
    let mut titles = std::collections::HashSet::new();
    for key in [LIBRARY_STORAGE_KEY, LIBRARY_RECENT_STORAGE_KEY] {
        if let Some(bucket) = data.get(key) {
            let bucket: LibraryBucket =
                serde_json::from_value(bucket.clone()).map_err(|_| invalid())?;
            titles.extend(
                bucket
                    .items
                    .into_values()
                    .filter(|item| !item.removed && !item.temp)
                    .map(|item| item.id),
            );
        }
    }
    Ok(Contents {
        titles: titles.len(),
        addons,
    })
}

/// Escribe sin dejar un archivo por la mitad si algo falla.
fn write(path: &Path, value: &Value) -> std::io::Result<()> {
    let temp = path.with_extension("tmp");
    std::fs::write(&temp, serde_json::to_vec_pretty(value)?)?;
    std::fs::rename(&temp, path)
}

/// Al abrir, antes de leer los datos: aplica la copia que se eligió restaurar, si hay una.
pub fn apply_pending(dir: &Path) {
    let pending = dir.join(PENDING);
    if !pending.exists() {
        return;
    }
    match read_json(&pending) {
        Some(backup) if check(&backup).is_ok() => {
            if let Err(error) = restore(dir, &backup) {
                eprintln!("[backup] no se pudo restaurar: {error}");
                return;
            }
        }
        _ => eprintln!("[backup] la copia pendiente no se puede leer"),
    }
    let _ = std::fs::remove_file(&pending);
}

fn restore(dir: &Path, backup: &Value) -> std::io::Result<()> {
    // Primero se copia todo lo actual; recién después se cambia algo.
    let previous = dir.join(PREVIOUS);
    std::fs::create_dir_all(&previous)?;
    let files: Vec<String> = KEYS.iter().map(|key| format!("{key}.json")).collect();
    for name in files.iter().map(String::as_str).chain([SETTINGS_FILE]) {
        let (current, saved) = (dir.join(name), previous.join(name));
        if current.exists() {
            std::fs::copy(&current, &saved)?;
        } else if saved.exists() {
            std::fs::remove_file(&saved)?;
        }
    }
    for (key, name) in KEYS.iter().zip(&files) {
        let path = dir.join(name);
        match backup["data"].get(*key) {
            Some(value) => write(&path, value)?,
            None if path.exists() => std::fs::remove_file(&path)?,
            None => {}
        }
    }
    // Los ajustes de esta computadora (carpetas, ventana, enlaces) quedan como estaban.
    let current = read_json(&dir.join(SETTINGS_FILE)).unwrap_or_else(|| json!({}));
    let mut settings = backup["settings"].as_object().cloned().unwrap_or_default();
    for key in LOCAL_SETTINGS {
        settings.remove(key);
        if let Some(value) = current.get(key) {
            settings.insert(key.into(), value.clone());
        }
    }
    write(&dir.join(SETTINGS_FILE), &Value::Object(settings))
}

fn date_of(backup: &Value) -> String {
    backup["created"]
        .as_str()
        .and_then(|d| chrono::DateTime::parse_from_rfc3339(d).ok())
        .map(|d| {
            d.with_timezone(&chrono::Local)
                .format(tr("%b %-d, %Y"))
                .to_string()
        })
        .unwrap_or_else(|| "—".into())
}

pub fn connect(app: &AppWindow) {
    let weak = app.as_weak();
    app.on_export_backup(move || {
        let Some(app) = weak.upgrade() else { return };
        let name = format!(
            "rustream-backup-{}.json",
            chrono::Local::now().format("%Y-%m-%d")
        );
        let Some(path) = rfd::FileDialog::new()
            .set_title(tr("Save the backup"))
            .set_file_name(name)
            .add_filter("JSON", &["json"])
            .save_file()
        else {
            return;
        };
        match write(&path, &collect(DesktopEnv::storage_dir())) {
            Ok(()) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                status(&app, "backup", &trf("Backup saved: {}", &[&name]), false);
            }
            Err(e) => status(
                &app,
                "backup",
                &trf("Couldn't save the backup: {}", &[&e]),
                true,
            ),
        }
    });

    let weak = app.as_weak();
    app.on_choose_backup(move || {
        let Some(app) = weak.upgrade() else { return };
        let Some(path) = rfd::FileDialog::new()
            .set_title(tr("Choose a backup"))
            .add_filter("JSON", &["json"])
            .pick_file()
        else {
            return;
        };
        let backup = read_json(&path).unwrap_or_default();
        match check(&backup) {
            Ok(contents) => {
                status(&app, "backup", "", false);
                app.set_backup_date(date_of(&backup).into());
                app.set_backup_titles(contents.titles as i32);
                app.set_backup_addons(contents.addons as i32);
                app.set_backup_chosen(true);
                CHOSEN.with(|c| *c.borrow_mut() = Some(backup));
            }
            Err(error) => {
                app.set_backup_chosen(false);
                status(&app, "backup", &error, true);
            }
        }
    });

    let weak = app.as_weak();
    app.on_cancel_backup(move || {
        CHOSEN.with(|c| c.borrow_mut().take());
        if let Some(app) = weak.upgrade() {
            app.set_backup_chosen(false);
        }
    });

    let weak = app.as_weak();
    app.on_restore_backup(move || {
        let Some(app) = weak.upgrade() else { return };
        let Some(backup) = CHOSEN.with(|c| c.borrow_mut().take()) else {
            return;
        };
        app.set_backup_chosen(false);
        let pending: PathBuf = DesktopEnv::storage_dir().join(PENDING);
        match write(&pending, &backup) {
            Ok(()) => {
                crate::updates::restart_after_exit();
                let _ = slint::quit_event_loop();
            }
            Err(e) => status(
                &app,
                "backup",
                &trf("Couldn't restore the backup: {}", &[&e]),
                true,
            ),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("rustream-backup-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn exports_and_restores() {
        let (from, to) = (folder("from"), folder("to"));
        let put = |dir: &Path, name: &str, value: Value| write(&dir.join(name), &value).unwrap();
        put(&from, "schema_version.json", json!(SCHEMA_VERSION));
        put(
            &from,
            "profile.json",
            serde_json::to_value(Profile::default()).unwrap(),
        );
        put(&from, "library.json", json!({"uid": null, "items": {}}));
        put(
            &from,
            "rustream-addons.json",
            json!({"order": [], "disabled": [{}]}),
        );
        // Las descargas son de esta computadora.
        put(&from, "rustream-preloads.json", json!([]));
        put(
            &from,
            SETTINGS_FILE,
            json!({"language": "es", "torrentDir": "/from"}),
        );
        let backup = collect(&from);
        assert_eq!(backup["settings"], json!({"language": "es"}));
        assert_eq!(
            check(&backup),
            Ok(Contents {
                titles: 0,
                addons: Profile::default().addons.len() + 1
            })
        );

        put(&to, "streams.json", json!({"old": true}));
        put(&to, "otro.json", json!(1));
        put(
            &to,
            SETTINGS_FILE,
            json!({"language": "en", "torrentDir": "/to"}),
        );
        put(&to, PENDING, backup);
        apply_pending(&to);
        assert_eq!(
            read_json(&to.join(SETTINGS_FILE)),
            Some(json!({"language": "es", "torrentDir": "/to"}))
        );
        assert!(to.join("rustream-addons.json").exists());
        assert!(!to.join("rustream-preloads.json").exists());
        assert!(to.join("profile.json").exists() && to.join("otro.json").exists());
        assert!(!to.join("streams.json").exists() && !to.join(PENDING).exists());
        assert_eq!(
            read_json(&to.join(PREVIOUS).join("streams.json")),
            Some(json!({"old": true}))
        );
        let _ = std::fs::remove_dir_all(&from);
        let _ = std::fs::remove_dir_all(&to);
    }

    #[test]
    fn rejects_other_files() {
        assert!(check(&json!({"a": 1})).is_err());
        assert!(check(&json!({"rustreamBackup": 1, "data": {}})).is_err());
        let newer = json!({"rustreamBackup": 1, "data": {"schema_version": SCHEMA_VERSION + 1}});
        assert!(check(&newer).unwrap_err().contains("newer"));
        let broken = json!({"rustreamBackup": 1, "data": {
            "schema_version": SCHEMA_VERSION, "profile": {"addons": 3}
        }});
        assert!(check(&broken).is_err());
    }
}
