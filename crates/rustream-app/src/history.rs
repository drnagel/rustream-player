//! Historial de navegación, para los botones "atrás" y "adelante" del mouse.
//!
//! La interfaz avisa cada vez que cambia de pantalla (`page-changed`). El reproductor no entra
//! en el historial: "atrás" lo cierra, como el botón ← de la pantalla.

use std::cell::RefCell;

use slint::ComponentHandle;

use crate::{AppWindow, PlayerState, Title};

const DETAIL_PAGE: i32 = 1;
const PLAYER_PAGE: i32 = 2;
/// Pantallas que se guardan como mucho.
const LIMIT: usize = 50;

#[derive(Clone)]
struct Entry {
    page: i32,
    /// En el detalle, el título abierto.
    title: Option<Title>,
}

#[derive(Default)]
struct History {
    current: Option<Entry>,
    back: Vec<Entry>,
    forward: Vec<Entry>,
}

thread_local! {
    static HISTORY: RefCell<History> = RefCell::new(History::default());
}

/// Empieza a registrar la navegación de la ventana.
pub fn install(app: &AppWindow) {
    let weak = app.as_weak();
    app.on_detail_back(move || {
        if let Some(app) = weak.upgrade() {
            detail_back(&app);
        }
    });
    HISTORY.with(|h| {
        h.borrow_mut().current = Some(entry(app, app.get_page()));
    });
    let weak = app.as_weak();
    app.on_page_changed(move |page| {
        let Some(app) = weak.upgrade() else { return };
        HISTORY.with(|h| {
            let mut h = h.borrow_mut();
            // Entrar y salir del reproductor no cuenta; tampoco volver a la misma pantalla
            // (pasa al ir hacia atrás o adelante, que ya movieron el historial).
            if page == PLAYER_PAGE || h.current.as_ref().is_some_and(|c| c.page == page) {
                return;
            }
            if let Some(previous) = h.current.take() {
                h.back.push(previous);
                if h.back.len() > LIMIT {
                    h.back.remove(0);
                }
            }
            h.forward.clear();
            h.current = Some(entry(&app, page));
        });
    });
}

/// Se va a abrir otro título sin salir del detalle (títulos parecidos, sugerencias): el actual
/// queda para volver.
pub fn open_from_detail(app: &AppWindow, next: &Title) {
    if app.get_page() != DETAIL_PAGE || app.get_selected().id == next.id {
        return;
    }
    HISTORY.with(|h| {
        let mut h = h.borrow_mut();
        if let Some(current) = h.current.take() {
            h.back.push(filled(app, current));
        }
        h.forward.clear();
        h.current = Some(Entry {
            page: DETAIL_PAGE,
            title: Some(next.clone()),
        });
    });
}

/// El botón "atrás" del detalle: al título anterior, si se llegó desde otro, o a la pantalla
/// desde la que se abrió.
pub fn detail_back(app: &AppWindow) {
    let from_title = HISTORY.with(|h| {
        h.borrow()
            .back
            .last()
            .is_some_and(|e| e.page == DETAIL_PAGE)
    });
    if from_title {
        back(app);
    } else {
        app.set_page(app.get_return_page());
    }
}

/// Vuelve a la pantalla anterior (o cierra el reproductor).
pub fn back(app: &AppWindow) {
    if app.get_page() == PLAYER_PAGE {
        app.global::<PlayerState>().invoke_stop();
        // Un enlace pegado vuelve a la pantalla desde donde se abrió.
        app.set_page(if app.get_playing_link() {
            app.get_player_return_page()
        } else {
            DETAIL_PAGE
        });
        app.set_player_return_page(DETAIL_PAGE);
        app.set_playing_link(false);
        return;
    }
    let target = HISTORY.with(|h| {
        let mut h = h.borrow_mut();
        let target = h.back.pop()?;
        if let Some(current) = h.current.take() {
            h.forward.push(filled(app, current));
        }
        h.current = Some(target.clone());
        Some(target)
    });
    if let Some(target) = target {
        show(app, target);
    }
}

/// Va a la pantalla siguiente, si antes se volvió atrás.
pub fn forward(app: &AppWindow) {
    if app.get_page() == PLAYER_PAGE {
        return;
    }
    let target = HISTORY.with(|h| {
        let mut h = h.borrow_mut();
        let target = h.forward.pop()?;
        if let Some(current) = h.current.take() {
            h.back.push(filled(app, current));
        }
        h.current = Some(target.clone());
        Some(target)
    });
    if let Some(target) = target {
        show(app, target);
    }
}

fn entry(app: &AppWindow, page: i32) -> Entry {
    Entry {
        page,
        title: (page == DETAIL_PAGE).then(|| app.get_selected()),
    }
}

/// Al dejar el detalle, guarda el título que estaba abierto (cuando se registró la pantalla
/// todavía podía estar cargándose).
fn filled(app: &AppWindow, mut entry: Entry) -> Entry {
    if entry.page == DETAIL_PAGE && app.get_page() == DETAIL_PAGE {
        entry.title = Some(app.get_selected());
    }
    entry
}

fn show(app: &AppWindow, entry: Entry) {
    if let Some(title) = entry.title.filter(|t| t.id != app.get_selected().id) {
        let place = format!("{DETAIL_PAGE}/{}", title.id);
        crate::scroll_memory::keeping(&place, || app.invoke_open_title(title));
    }
    // El ítem marcado en la barra lateral.
    let nav = match entry.page {
        0 => Some(0),
        7 => Some(1),
        6 => Some(2),
        4 => Some(3),
        5 | 8 => Some(4),
        crate::calendar::PAGE => Some(5),
        _ => None,
    };
    if let Some(nav) = nav {
        app.set_nav(nav);
    }
    app.set_page(entry.page);
    if entry.page == crate::calendar::PAGE {
        app.invoke_open_calendar();
    }
}
