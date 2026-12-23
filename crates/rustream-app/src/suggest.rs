//! Sugerencias de la búsqueda: las últimas búsquedas (con el campo vacío o que empiecen igual) y
//! títulos que coinciden con lo que se va escribiendo, del primer addon con búsqueda.

use std::cell::RefCell;
use std::time::Duration;

use rustream_env::stremio_core::runtime::msg::{Action, ActionCtx};
use rustream_env::stremio_core::runtime::RuntimeAction;
use rustream_env::stremio_core::types::resource::MetaItemPreview;
use rustream_env::DesktopEnv;
use slint::{ComponentHandle, ModelRc, VecModel};

use crate::bridge;
use crate::i18n::tr;
use crate::{AppWindow, Suggestion, Title};

/// Se pregunta recién cuando se deja de escribir por este tiempo.
const DELAY: Duration = Duration::from_millis(280);
/// Con menos letras que esto no se buscan títulos.
const MIN_LETTERS: usize = 2;
const MAX_TITLES: usize = 7;
/// Búsquedas anteriores: con el campo vacío y mientras se escribe.
const MAX_HISTORY: usize = 8;
const MAX_HISTORY_TYPING: usize = 3;

#[derive(Default)]
struct State {
    query: String,
    titles: Vec<MetaItemPreview>,
    /// Títulos que faltan pedir, un rato después de la última letra.
    timer: slint::Timer,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

pub fn connect(app: &AppWindow) {
    let weak = app.as_weak();
    app.on_search_edited(move |text| {
        let Some(app) = weak.upgrade() else { return };
        let query = text.trim().to_string();
        STATE.with(|s| {
            let mut s = s.borrow_mut();
            // Mientras llegan los nuevos quedan los que todavía coinciden.
            let words = query.to_lowercase();
            if query.chars().count() < MIN_LETTERS {
                s.titles.clear();
            } else {
                s.titles.retain(|t| t.name.to_lowercase().contains(&words));
            }
            s.query = query.clone();
            // Un magnet o una URL no se busca.
            if query.chars().count() < MIN_LETTERS || crate::open_link::parse(&query).is_some() {
                s.timer.stop();
            } else {
                let weak = app.as_weak();
                s.timer.start(slint::TimerMode::SingleShot, DELAY, move || {
                    fetch(weak.clone(), query.clone())
                });
            }
        });
        show(&app);
    });
    let weak = app.as_weak();
    app.on_choose_suggestion(move |item| {
        let Some(app) = weak.upgrade() else { return };
        if item.id.is_empty() {
            app.set_search_query(item.text.clone());
            app.invoke_search(item.text);
            app.set_page(3);
            return;
        }
        app.set_search_query("".into());
        app.set_return_page(match app.get_page() {
            1 => app.get_return_page(),
            page => page,
        });
        let title = Title {
            id: item.id,
            kind: item.kind,
            name: item.text,
            year: item.year,
            ..Default::default()
        };
        crate::history::open_from_detail(&app, &title);
        app.set_page(1);
        app.invoke_open_title(title);
    });
    let weak = app.as_weak();
    app.on_clear_search_history(move || {
        bridge::dispatch(RuntimeAction {
            field: None,
            action: Action::Ctx(ActionCtx::ClearSearchHistory),
        });
        if let Some(app) = weak.upgrade() {
            show(&app);
        }
    });
}

fn fetch(weak: slint::Weak<AppWindow>, query: String) {
    let urls = bridge::with(|b| {
        let runtime = b.runtime().clone();
        let model = runtime.model().ok()?;
        let addons = &model.ctx.profile.addons;
        Some(
            ["movie", "series"]
                .iter()
                .filter_map(|kind| crate::related::catalog_url(addons, kind, "search", &query))
                .collect::<Vec<_>>(),
        )
    })
    .flatten()
    .unwrap_or_default();
    if urls.is_empty() {
        return;
    }
    DesktopEnv::spawn(async move {
        let lists =
            futures::future::join_all(urls.iter().map(|url| crate::related::load_catalog(url)))
                .await;
        let titles = merge(&query, lists);
        let _ = weak.upgrade_in_event_loop(move |app| {
            let current = STATE.with(|s| {
                let mut s = s.borrow_mut();
                let current = s.query == query;
                if current {
                    s.titles = titles;
                }
                current
            });
            if current {
                show(&app);
            }
        });
    });
}

/// Junta películas y series: primero las que empiezan con lo escrito; si no, una de cada una, en
/// el orden en que las dio el addon.
fn merge(query: &str, lists: Vec<Vec<MetaItemPreview>>) -> Vec<MetaItemPreview> {
    let query = query.to_lowercase();
    let mut all: Vec<(usize, MetaItemPreview)> = lists
        .into_iter()
        .flat_map(|list| list.into_iter().enumerate())
        .collect();
    all.sort_by_key(|(i, t)| (!t.name.to_lowercase().starts_with(&query), *i));
    all.into_iter().map(|(_, t)| t).take(MAX_TITLES).collect()
}

/// Las búsquedas anteriores que vienen al caso, la más nueva primero.
fn history(query: &str) -> Vec<String> {
    let mut items: Vec<_> = bridge::with(|b| {
        let model = b.runtime().model().ok()?;
        Some(
            model
                .ctx
                .search_history
                .items
                .iter()
                .map(|(text, at)| (*at, text.clone()))
                .collect(),
        )
    })
    .flatten()
    .unwrap_or_default();
    items.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    let query = query.to_lowercase();
    items
        .into_iter()
        .map(|(_, text)| text)
        .filter(|text| {
            let text = text.to_lowercase();
            text != query && text.starts_with(&query)
        })
        .take(if query.is_empty() {
            MAX_HISTORY
        } else {
            MAX_HISTORY_TYPING
        })
        .collect()
}

fn show(app: &AppWindow) {
    let rows: Vec<Suggestion> = STATE.with(|s| {
        let s = s.borrow();
        let past = history(&s.query).into_iter().map(|text| Suggestion {
            text: text.into(),
            ..Default::default()
        });
        let titles = s.titles.iter().map(|t| {
            let year = t.release_info.clone().unwrap_or_default();
            let kind = match t.r#type.as_str() {
                "series" => tr("Show"),
                _ => tr("Movie"),
            };
            Suggestion {
                id: t.id.as_str().into(),
                kind: t.r#type.as_str().into(),
                text: t.name.as_str().into(),
                detail: if year.is_empty() {
                    kind.into()
                } else {
                    format!("{kind} · {year}").into()
                },
                year: year.into(),
            }
        });
        past.chain(titles).collect()
    });
    app.set_suggestions(ModelRc::new(VecModel::from(rows)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_lists() {
        let list = |names: &[&str]| -> Vec<MetaItemPreview> {
            names
                .iter()
                .map(|n| {
                    serde_json::from_value(serde_json::json!({"id": n, "type": "movie", "name": n}))
                        .unwrap()
                })
                .collect()
        };
        let merged = merge(
            "dark",
            vec![
                list(&["The Dark Knight", "Dark City"]),
                list(&["Dark", "His Dark Materials"]),
            ],
        );
        let names: Vec<&str> = merged.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(
            names,
            ["Dark", "Dark City", "The Dark Knight", "His Dark Materials"]
        );
    }
}
