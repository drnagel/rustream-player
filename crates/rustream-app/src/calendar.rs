//! Calendario: los episodios de las series de la biblioteca, por fecha de estreno. Para
//! "agendar" una serie alcanza con agregarla a la biblioteca.
//!
//! Stremio arma el calendario con su servidor; acá se le pide la ficha de cada serie al primer
//! addon instalado que da metadatos de series (Cinemeta, normalmente) y se ordenan los episodios
//! por la fecha `released`. Las fichas se guardan en memoria y se vuelven a pedir cada hora.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use chrono::{Datelike, Days, Local, Months, NaiveDate};
use rustream_env::model::DesktopModel;
use rustream_env::stremio_core::types::addon::ResourcePath;
use rustream_env::stremio_core::types::resource::MetaItem;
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
/// Episodios que se muestran en "Próximos episodios".
const UPCOMING: usize = 30;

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
struct Calendar {
    /// Primer día del mes que se muestra.
    month: Option<NaiveDate>,
    /// Episodios de cada serie (por id) y cuándo se pidieron.
    series: HashMap<String, (Instant, Vec<Ep>)>,
    /// Series que se están pidiendo.
    loading: HashSet<String>,
    key: String,
}

thread_local! {
    static CALENDAR: RefCell<Calendar> = RefCell::new(Calendar::default());
}

fn today() -> NaiveDate {
    Local::now().date_naive()
}

fn first_of_month(date: NaiveDate) -> NaiveDate {
    date.with_day(1).expect("el día 1 existe")
}

pub fn connect(app: &AppWindow) {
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
        app.set_return_page(PAGE);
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
fn fetch() {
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
                .is_some_and(|(at, _)| at.elapsed() < STALE);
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
            let episodes = load(url.as_str()).await.map(|meta| {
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
                    c.series
                        .insert(id, (Instant::now(), episodes.unwrap_or_default()));
                    c.key.clear();
                });
                bridge::schedule_refresh();
            });
        });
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
}
