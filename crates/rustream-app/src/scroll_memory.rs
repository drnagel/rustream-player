//! Dónde había quedado cada lista, para volver a la misma altura al salir de un título.
//!
//! La interfaz crea cada pantalla al entrar y la borra al salir, así que las posiciones se
//! guardan acá. Cada una tiene un nombre: el número de la pantalla, seguido de lo que muestra
//! (`7/0/1/0`: Descubrir con esos filtros) y, en una fila de pósters, su título (`0#Películas`).

use std::cell::RefCell;
use std::collections::HashMap;

use slint::ComponentHandle;

use crate::{AppWindow, ScrollMemory};

thread_local! {
    static POSITIONS: RefCell<HashMap<String, f32>> = RefCell::new(HashMap::new());
}

pub fn connect(app: &AppWindow) {
    let memory = app.global::<ScrollMemory>();
    memory
        .on_load(|name| POSITIONS.with(|p| p.borrow().get(name.as_str()).copied().unwrap_or(0.0)));
    memory.on_save(|name, position| {
        if !name.is_empty() {
            POSITIONS.with(|p| p.borrow_mut().insert(name.into(), position));
        }
    });
    memory.on_forget(|name| forget(&name));
}

/// Olvida una posición y las que dependen de ella (los filtros, episodios o filas de adentro).
pub fn forget(name: &str) {
    POSITIONS.with(|p| p.borrow_mut().retain(|key, _| !belongs(key, name)));
}

fn belongs(key: &str, name: &str) -> bool {
    key.strip_prefix(name)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', '#']))
}

/// Corre `f` sin que se pierdan las posiciones de `name` (volver a un título lo abre de nuevo).
pub fn keeping(name: &str, f: impl FnOnce()) {
    let kept: Vec<(String, f32)> = POSITIONS.with(|p| {
        p.borrow()
            .iter()
            .filter(|(key, _)| belongs(key, name))
            .map(|(key, position)| (key.clone(), *position))
            .collect()
    });
    f();
    POSITIONS.with(|p| p.borrow_mut().extend(kept));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forgets_only_what_belongs() {
        let set = |name: &str| POSITIONS.with(|p| p.borrow_mut().insert(name.into(), -10.0));
        let has = |name: &str| POSITIONS.with(|p| p.borrow().contains_key(name));
        for name in ["0", "0#Movies", "1/tt1/e", "1/tt12/e"] {
            set(name);
        }
        keeping("1/tt1", || forget("1/tt1"));
        assert!(has("1/tt1/e"));
        forget("1/tt1");
        assert!(!has("1/tt1/e") && has("1/tt12/e") && has("0"));
        forget("0");
        assert!(!has("0") && !has("0#Movies") && has("1/tt12/e"));
    }
}
