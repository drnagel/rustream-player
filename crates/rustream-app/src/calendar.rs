//! Calendario: los episodios de las series de la biblioteca, por fecha de estreno. Para
//! "agendar" una serie alcanza con agregarla a la biblioteca.
//!
//! Stremio arma el calendario con su servidor; acá se le pide la ficha de cada serie al primer
//! addon instalado que da metadatos de series (Cinemeta, normalmente) y se ordenan los episodios
//! por la fecha `released`. Las fichas se guardan en memoria y se vuelven a pedir cada hora.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use chrono::{DateTime, Datelike, Days, Local, Months, NaiveDate, Utc};
use rustream_env::model::DesktopModel;
use rustream_env::stremio_core::types::addon::ResourcePath;
use rustream_env::stremio_core::types::library::LibraryItem;
use rustream_env::stremio_core::types::resource::{MetaItem, Video};
use rustream_env::DesktopEnv;
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use crate::bridge::{self, Bridge};
use crate::i18n::{tr, trf};
use crate::images::Kind;
use crate::{AppWindow, CalendarDay, CalendarEpisode, Episode, Title};

/// Pantalla del calendario (`page` en `app.slint`).
pub const PAGE: i32 = 9;
/// Cada cuánto se vuelven a pedir las fichas.
const STALE: Duration = Duration::from_secs(60 * 60);
/// Cuánto se espera para volver a pedir una serie que falló.
const RETRY: Duration = Duration::from_secs(2 * 60);
/// Pedidos a la vez, para no lanzar uno por cada serie de la biblioteca de golpe.
static REQUESTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(6);
/// Episodios que se muestran en "Próximos episodios".
const UPCOMING: usize = 30;
/// Aviso de episodios nuevos: cuánto se espera después de abrir y cada cuánto se vuelve a mirar.
const NOTICE_DELAY: Duration = Duration::from_secs(8);
const NOTICE_INTERVAL: Duration = Duration::from_secs(30 * 60);
/// Se avisa de lo que salió en estos últimos días.
const NOTICE_DAYS: i64 = 7;
/// Avisos que se muestran en Inicio (los demás se cuentan).
const NOTICE_CARDS: usize = 3;
/// Episodios de los que ya se avisó (en la carpeta de datos).
const NOTICED_FILE: &str = "rustream-episodes.json";

#[derive(Clone)]
struct Ep {
    series_id: String,
    series_name: String,
    poster: Option<String>,
    video_id: String,
    season: u32,
    episode: u32,
    title: String,
    date: NaiveDate,
}

#[derive(Default)]
struct Notices {
    enabled: bool,
    /// Episodios descartados y cuándo salieron. `None`: todavía no se leyó el archivo.
    seen: Option<HashMap<String, DateTime<Utc>>>,
    key: String,
    first: slint::Timer,
    again: slint::Timer,
}

#[derive(Default)]
struct Calendar {
    /// Primer día del mes que se muestra.
    month: Option<NaiveDate>,
    /// Episodios de cada serie (por id) y cuándo se pidieron.
    series: HashMap<String, (Instant, Vec<Ep>)>,
    /// Los videos de cada serie, sin textos ni imágenes: para saber cuáles faltan ver.
    videos: HashMap<String, Vec<Video>>,
    /// Series que se están pidiendo.
    loading: HashSet<String>,
    key: String,
}

thread_local! {
    static CALENDAR: RefCell<Calendar> = RefCell::new(Calendar::default());
    static NOTICES: RefCell<Notices> = RefCell::new(Notices::default());
}

fn today() -> NaiveDate {
    Local::now().date_naive()
}

fn first_of_month(date: NaiveDate) -> NaiveDate {
    date.with_day(1).expect("el día 1 existe")
}

pub fn connect(app: &AppWindow) {
    let check = || {
        if NOTICES.with(|n| n.borrow().enabled) {
            fetch();
            bridge::schedule_refresh();
        }
    };
    NOTICES.with(|n| {
        let n = n.borrow();
        n.first
            .start(slint::TimerMode::SingleShot, NOTICE_DELAY, check);
        n.again
            .start(slint::TimerMode::Repeated, NOTICE_INTERVAL, check);
    });
    app.on_dismiss_notices(|| {
        let shown = bridge::with(|b| {
            let runtime = b.runtime().clone();
            let model = runtime.model().ok()?;
            Some(new_episodes(&model))
        })
        .flatten()
        .unwrap_or_default();
        mark_noticed(shown.into_iter().map(|(ep, at)| (ep.video_id, at)));
    });
    app.on_open_calendar(|| {
        CALENDAR.with(|c| {
            let mut c = c.borrow_mut();
            c.month.get_or_insert_with(|| first_of_month(today()));
            c.key.clear();
        });
        fetch();
        bridge::schedule_refresh();
    });
    app.on_calendar_step(|step| {
        CALENDAR.with(|c| {
            let mut c = c.borrow_mut();
            let month = c.month.unwrap_or_else(|| first_of_month(today()));
            c.month = if step < 0 {
                month.checked_sub_months(Months::new(step.unsigned_abs()))
            } else {
                month.checked_add_months(Months::new(step as u32))
            }
            .or(Some(month));
            c.key.clear();
        });
        bridge::schedule_refresh();
    });
    app.on_calendar_today(|| {
        CALENDAR.with(|c| {
            let mut c = c.borrow_mut();
            c.month = Some(first_of_month(today()));
            c.key.clear();
        });
        bridge::schedule_refresh();
    });
    let weak = app.as_weak();
    app.on_open_calendar_episode(move |episode| {
        let Some(app) = weak.upgrade() else { return };
        // Desde el calendario o desde el aviso de Inicio.
        app.set_return_page(app.get_page());
        mark_noticed([(episode.video_id.to_string(), Utc::now())]);
        app.set_page(1);
        app.invoke_open_title(Title {
            id: episode.series_id.clone(),
            kind: "series".into(),
            name: episode.series_name.clone(),
            ..Default::default()
        });
        app.invoke_select_episode(Episode {
            id: episode.video_id,
            ..Default::default()
        });
    });
}

/// Pide las fichas de las series de la biblioteca que faltan (o que ya son viejas).
pub(crate) fn fetch() {
    let Some(runtime) = bridge::with(|b| b.runtime().clone()) else {
        return;
    };
    let Ok(model) = runtime.model() else { return };
    let series: Vec<(String, String, Option<String>)> = model
        .ctx
        .library
        .items
        .values()
        .filter(|i| !i.removed && !i.temp && i.r#type == "series")
        .map(|i| {
            (
                i.id.clone(),
                i.name.clone(),
                i.poster.as_ref().map(|u| u.to_string()),
            )
        })
        .collect();
    for (id, name, poster) in series {
        let path = ResourcePath::without_extra("meta", "series", &id);
        let Some(addon) = model
            .ctx
            .profile
            .addons
            .iter()
            .find(|a| a.manifest.is_resource_supported(&path))
        else {
            continue;
        };
        let start = CALENDAR.with(|c| {
            let mut c = c.borrow_mut();
            let fresh = c
                .series
                .get(&id)
                .is_some_and(|(until, _)| Instant::now() < *until);
            !fresh && c.loading.insert(id.clone())
        });
        if !start {
            continue;
        }
        let mut url = addon.transport_url.clone();
        let Ok(mut segments) = url.path_segments_mut() else {
            continue;
        };
        segments
            .pop()
            .extend(["meta", "series", &format!("{id}.json")]);
        drop(segments);
        DesktopEnv::spawn(async move {
            let meta = {
                let _turn = REQUESTS.acquire().await;
                load(url.as_str()).await
            };
            let videos: Option<Vec<Video>> = meta.as_ref().map(|meta| {
                meta.videos
                    .iter()
                    .map(|video| Video {
                        overview: None,
                        thumbnail: None,
                        streams: vec![],
                        trailer_streams: vec![],
                        ..video.clone()
                    })
                    .collect()
            });
            let episodes = meta.map(|meta| {
                meta.videos
                    .iter()
                    .filter_map(|video| {
                        let info = video.series_info.as_ref()?;
                        Some(Ep {
                            series_id: id.clone(),
                            series_name: if name.is_empty() {
                                meta.preview.name.clone()
                            } else {
                                name.clone()
                            },
                            poster: poster
                                .clone()
                                .or_else(|| meta.preview.poster.as_ref().map(|u| u.to_string())),
                            video_id: video.id.clone(),
                            season: info.season,
                            episode: info.episode,
                            title: video.title.clone(),
                            date: video.released?.date_naive(),
                        })
                    })
                    .collect::<Vec<_>>()
            });
            let _ = slint::invoke_from_event_loop(move || {
                CALENDAR.with(|c| {
                    let mut c = c.borrow_mut();
                    c.loading.remove(&id);
                    if let Some(videos) = videos {
                        c.videos.insert(id.clone(), videos);
                    }
                    // Si el pedido falló quedan los episodios que ya se tenían y se reintenta
                    // pronto.
                    let (wait, episodes) = match episodes {
                        Some(episodes) => (STALE, episodes),
                        None => (
                            RETRY,
                            c.series.remove(&id).map(|(_, old)| old).unwrap_or_default(),
                        ),
                    };
                    c.series.insert(id, (Instant::now() + wait, episodes));
                    c.key.clear();
                });
                bridge::schedule_refresh();
            });
        });
    }
}

pub(crate) fn set_notices(enabled: bool) {
    NOTICES.with(|n| {
        let mut n = n.borrow_mut();
        // Al prenderlo de nuevo, se mira enseguida.
        if enabled && !n.enabled && !n.first.running() {
            slint::Timer::single_shot(Duration::ZERO, fetch);
        }
        n.enabled = enabled;
        n.key.clear();
    });
}

/// Si ya se vieron todos los episodios estrenados de una serie (los especiales no cuentan).
/// `None` si no es una serie o todavía no se bajó su ficha.
pub(crate) fn all_watched(item: &LibraryItem) -> Option<bool> {
    if item.r#type != "series" {
        return None;
    }
    CALENDAR.with(|c| {
        let c = c.borrow();
        let videos = c.videos.get(&item.id)?;
        let now = Utc::now();
        let mut released = videos
            .iter()
            .filter(|v| {
                v.series_info.as_ref().is_some_and(|s| s.season > 0)
                    && v.released.is_some_and(|d| d <= now)
            })
            .peekable();
        released.peek()?;
        let watched = item.state.watched_bitfield(videos);
        Some(released.all(|v| watched.get_video(&v.id)))
    })
}

/// Si hay que avisar de un episodio que salió en `released`: es de estos días y salió después de
/// agregar la serie (al agregar una con muchos episodios no se avisa de los viejos).
fn is_news(released: DateTime<Utc>, added: Option<DateTime<Utc>>, now: DateTime<Utc>) -> bool {
    released <= now
        && now - released <= chrono::Duration::days(NOTICE_DAYS)
        && added.is_none_or(|added| released >= added)
}

/// Episodios de la biblioteca que salieron hace poco y no se vieron, el más nuevo primero.
fn new_episodes(model: &DesktopModel) -> Vec<(Ep, DateTime<Utc>)> {
    let now = Utc::now();
    let mut found = vec![];
    CALENDAR.with(|c| {
        let c = c.borrow();
        for item in model.ctx.library.items.values() {
            if item.removed || item.temp || item.r#type != "series" || item.state.no_notif {
                continue;
            }
            let (Some(videos), Some((_, eps))) = (c.videos.get(&item.id), c.series.get(&item.id))
            else {
                continue;
            };
            let mut news = videos
                .iter()
                .filter(|v| v.series_info.as_ref().is_some_and(|s| s.season > 0))
                .filter_map(|v| Some((v, v.released?)))
                .filter(|(_, released)| is_news(*released, item.ctime, now))
                .peekable();
            if news.peek().is_none() {
                continue;
            }
            let watched = item.state.watched_bitfield(videos);
            for (video, released) in news {
                if watched.get_video(&video.id) {
                    continue;
                }
                if let Some(ep) = eps.iter().find(|e| e.video_id == video.id) {
                    found.push((ep.clone(), released));
                }
            }
        }
    });
    NOTICES.with(|n| {
        let mut n = n.borrow_mut();
        let seen = n.seen.get_or_insert_with(read_noticed);
        found.retain(|(ep, _)| !seen.contains_key(&ep.video_id));
    });
    found.sort_by(|(a, at_a), (b, at_b)| {
        (at_b, &a.series_name, a.episode).cmp(&(at_a, &b.series_name, b.episode))
    });
    found
}

fn read_noticed() -> HashMap<String, DateTime<Utc>> {
    std::fs::read(DesktopEnv::storage_dir().join(NOTICED_FILE))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// Ya se avisó de estos episodios: no se vuelven a mostrar.
fn mark_noticed(episodes: impl IntoIterator<Item = (String, DateTime<Utc>)>) {
    NOTICES.with(|n| {
        let mut n = n.borrow_mut();
        let seen = n.seen.get_or_insert_with(read_noticed);
        seen.extend(episodes);
        // Los viejos ya no pueden volver a aparecer.
        let limit = Utc::now() - chrono::Duration::days(NOTICE_DAYS * 2);
        seen.retain(|_, released| *released > limit);
        let path = DesktopEnv::storage_dir().join(NOTICED_FILE);
        if let Err(error) = serde_json::to_vec(seen)
            .map_err(std::io::Error::from)
            .and_then(|bytes| std::fs::write(path, bytes))
        {
            eprintln!("[calendar] no se pudo guardar {NOTICED_FILE}: {error}");
        }
    });
    bridge::schedule_refresh();
}

/// El aviso de Inicio y el número al lado de "Calendario".
pub(crate) fn refresh_notices(b: &mut Bridge, app: &AppWindow, model: &DesktopModel) {
    let news = if NOTICES.with(|n| n.borrow().enabled) {
        new_episodes(model)
    } else {
        vec![]
    };
    let cards: Vec<CalendarEpisode> = news
        .iter()
        .take(NOTICE_CARDS)
        .map(|(ep, _)| episode_item(b, ep, true))
        .collect();
    let key = news
        .iter()
        .map(|(ep, _)| ep.video_id.as_str())
        .chain(cards.iter().map(|c| if c.has_poster { "+" } else { "-" }))
        .collect::<Vec<_>>()
        .join("|");
    let changed = NOTICES.with(|n| {
        let mut n = n.borrow_mut();
        // Nunca vacía, para que la primera vez (o al cambiar de idioma) siempre se actualice.
        let key = format!("·{key}");
        let changed = n.key != key;
        n.key = key;
        changed
    });
    if changed {
        app.set_new_episodes_count(news.len() as i32);
        app.set_new_episodes(ModelRc::new(VecModel::from(cards)));
    }
}

async fn load(url: &str) -> Option<MetaItem> {
    let response = DesktopEnv::http()
        .get(url)
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?;
    let mut value: serde_json::Value = response.json().await.ok()?;
    serde_json::from_value(value.get_mut("meta")?.take()).ok()
}

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const WEEKDAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

/// "vie 12 dic"
fn date_label(date: NaiveDate) -> String {
    let weekday = tr(WEEKDAYS[date.weekday().num_days_from_monday() as usize]);
    let month: String = tr(MONTHS[date.month0() as usize]).chars().take(3).collect();
    let label = format!("{weekday} {} {}", date.day(), month);
    if date == today() {
        trf("Today · {}", &[&label])
    } else {
        label
    }
}

fn episode_item(b: &mut Bridge, ep: &Ep, with_date: bool) -> CalendarEpisode {
    let poster = ep
        .poster
        .as_deref()
        .and_then(|url| b.image(url, Kind::Poster));
    CalendarEpisode {
        series_id: ep.series_id.as_str().into(),
        video_id: ep.video_id.as_str().into(),
        series_name: ep.series_name.as_str().into(),
        label: trf("S{} E{}", &[&ep.season, &ep.episode]).into(),
        title: crate::bridge::clean_text(&ep.title).into(),
        date: if with_date {
            date_label(ep.date).into()
        } else {
            SharedString::new()
        },
        has_poster: poster.is_some(),
        poster: poster.unwrap_or_default(),
    }
}

/// Rearma la pantalla (lo llama `bridge` en cada refresco mientras se ve el calendario).
pub(crate) fn refresh(b: &mut Bridge, app: &AppWindow, model: &DesktopModel) {
    if app.get_page() != PAGE {
        return;
    }
    let library_series: HashSet<String> = model
        .ctx
        .library
        .items
        .values()
        .filter(|i| !i.removed && !i.temp && i.r#type == "series")
        .map(|i| i.id.clone())
        .collect();
    let (month, episodes, loading) = CALENDAR.with(|c| {
        let c = c.borrow();
        let mut episodes: Vec<Ep> = c
            .series
            .iter()
            .filter(|(id, _)| library_series.contains(*id))
            .flat_map(|(_, (_, eps))| eps.iter().cloned())
            .collect();
        episodes.sort_by(|a, b| {
            (a.date, &a.series_name, a.season, a.episode).cmp(&(
                b.date,
                &b.series_name,
                b.season,
                b.episode,
            ))
        });
        (
            c.month.unwrap_or_else(|| first_of_month(today())),
            episodes,
            !c.loading.is_empty(),
        )
    });
    let today = today();

    // Grilla de 6 semanas, de lunes a domingo, desde la semana del día 1.
    let start = month - Days::new(u64::from(month.weekday().num_days_from_monday()));
    let mut days = Vec::with_capacity(42);
    for i in 0..42 {
        let date = start + Days::new(i);
        let items: Vec<CalendarEpisode> = episodes
            .iter()
            .filter(|e| e.date == date)
            .map(|e| episode_item(b, e, false))
            .collect();
        days.push(CalendarDay {
            day: date.day() as i32,
            in_month: date.month() == month.month(),
            today: date == today,
            episodes: ModelRc::new(VecModel::from(items)),
        });
    }
    let upcoming: Vec<CalendarEpisode> = episodes
        .iter()
        .filter(|e| e.date >= today)
        .take(UPCOMING)
        .map(|e| episode_item(b, e, true))
        .collect();

    let posters = days
        .iter()
        .map(|d| d.episodes.iter().filter(|e| e.has_poster).count())
        .sum::<usize>()
        + upcoming.iter().filter(|e| e.has_poster).count();
    let key = format!(
        "{month}|{}|{}|{posters}|{loading}|{}",
        episodes.len(),
        upcoming.len(),
        library_series.len()
    );
    let changed = CALENDAR.with(|c| {
        let mut c = c.borrow_mut();
        let changed = c.key != key;
        c.key = key;
        changed
    });
    if !changed {
        return;
    }
    app.set_calendar_month(
        format!("{} {}", tr(MONTHS[month.month0() as usize]), month.year()).into(),
    );
    app.set_calendar_weekdays(ModelRc::new(VecModel::from(
        WEEKDAYS
            .iter()
            .map(|d| SharedString::from(tr(d)))
            .collect::<Vec<_>>(),
    )));
    app.set_calendar_days(ModelRc::new(VecModel::from(days)));
    app.set_calendar_upcoming(ModelRc::new(VecModel::from(upcoming)));
    app.set_calendar_status(
        if library_series.is_empty() {
            tr("Add series to your library to see their new episodes here.")
        } else if loading && episodes.is_empty() {
            tr("Loading episodes…")
        } else {
            ""
        }
        .into(),
    );
}

/// Cambió el idioma: se vuelve a armar con los nombres nuevos.
pub(crate) fn language_changed() {
    CALENDAR.with(|c| c.borrow_mut().key.clear());
    NOTICES.with(|n| n.borrow_mut().key.clear());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_news() {
        let day = |d: i64| DateTime::<Utc>::from_timestamp(1_766_000_000 + d * 86_400, 0).unwrap();
        let now = day(0);
        assert!(is_news(day(-1), None, now));
        assert!(is_news(day(-1), Some(day(-30)), now));
        // Todavía no salió, salió hace mucho o ya había salido al agregar la serie.
        assert!(!is_news(day(1), None, now));
        assert!(!is_news(day(-NOTICE_DAYS - 1), None, now));
        assert!(!is_news(day(-3), Some(day(-2)), now));
    }
}
