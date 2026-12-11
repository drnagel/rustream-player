//! Zoom de la interfaz (Ajustes → Zoom): Slint dibuja con la escala del sistema multiplicada por
//! el zoom elegido. Se aplica en el momento, mandándole a la ventana un cambio de escala; si el
//! sistema cambia la suya (otra pantalla), `mouse.rs` avisa y se vuelve a aplicar.

use std::cell::Cell;
use std::time::Duration;

use slint::platform::WindowEvent;
use slint::winit_030::WinitWindowAccessor;
use slint::ComponentHandle;

use crate::AppWindow;

/// Zooms que se ofrecen en Ajustes.
pub const LEVELS: [f64; 5] = [0.75, 1.0, 1.25, 1.5, 1.75];

thread_local! {
    static ZOOM: Cell<f64> = const { Cell::new(1.0) };
}

/// El zoom elegido (1 = normal).
pub fn current() -> f64 {
    ZOOM.with(Cell::get)
}

/// Cambia el zoom y lo aplica a la ventana.
pub fn set(app: &AppWindow, zoom: f64) {
    ZOOM.with(|z| z.set(zoom));
    app.set_zoom_factor(zoom as f32);
    apply(app.as_weak());
}

/// Aplica el zoom (escala del sistema × zoom). Si la ventana todavía no existe, reintenta.
pub fn apply(weak: slint::Weak<AppWindow>) {
    let Some(app) = weak.upgrade() else { return };
    let Some(system) = app.window().with_winit_window(|w| w.scale_factor()) else {
        slint::Timer::single_shot(Duration::from_millis(50), move || apply(weak));
        return;
    };
    let scale = (system * current()) as f32;
    if (app.window().scale_factor() - scale).abs() > f32::EPSILON {
        let _ = app
            .window()
            .dispatch_event_with_result(WindowEvent::ScaleFactorChanged {
                scale_factor: scale,
            });
        // Slint no recalcula solo el tamaño lógico de la ventana con la escala nueva.
        let size = app.window().size().to_logical(scale);
        let _ = app
            .window()
            .dispatch_event_with_result(WindowEvent::Resized { size });
    }
}
