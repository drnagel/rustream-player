//! Tamaño de la ventana al abrir: el último que dejó el usuario (si entra en la pantalla) o,
//! la primera vez, una parte grande del monitor. Antes siempre abría en 1280 × 820, que en un
//! monitor de 1440p o más se ve chico.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use slint::winit_030::winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use slint::winit_030::winit::window::Window;
use slint::winit_030::WinitWindowAccessor;
use slint::ComponentHandle;

use crate::settings::Settings;
use crate::AppWindow;

/// Parte del monitor que ocupa la ventana la primera vez (parecido a Stremio). El alto es el
/// del contenido: la barra de título va aparte.
const WIDTH_PART: f64 = 0.68;
const HEIGHT_PART: f64 = 0.74;
/// Cuánto más arriba del centro va la ventana (parte del alto del monitor): la barra de menús
/// es más fina que el Dock o la barra de tareas, que van abajo.
const RAISE: f64 = 0.025;
/// Tamaño mínimo (el de `AppWindow`) y el de siempre, para pantallas chicas.
const MIN: (f64, f64) = (960.0, 600.0);
const DEFAULT: (f64, f64) = (1280.0, 820.0);

thread_local! {
    /// Último tamaño lógico (ancho, alto) y si estaba maximizada.
    static LAST: Cell<Option<(f64, f64, bool)>> = const { Cell::new(None) };
    /// Ajustes donde se guarda, y el temporizador que espera a que termine de cambiar.
    static SETTINGS: RefCell<Option<Rc<RefCell<Settings>>>> = const { RefCell::new(None) };
    static SAVE: slint::Timer = slint::Timer::default();
    /// El tamaño que puso la app al abrir: ese no se guarda (solo lo que cambie el usuario).
    static REQUESTED: Cell<Option<(f64, f64)>> = const { Cell::new(None) };
    /// Con la ventana flotante no se guarda el tamaño.
    static PAUSED: Cell<bool> = const { Cell::new(false) };
}

/// Se guarda un rato después del último cambio de tamaño. No se espera al cierre: en macOS,
/// "Salir" (⌘Q) termina el proceso sin volver de `app.run()`.
const SAVE_DELAY: Duration = Duration::from_millis(800);

/// Pone el tamaño inicial (el guardado en `settings` o, la primera vez, según el monitor),
/// centra la ventana en su monitor y guarda los cambios de tamaño que haga el usuario.
pub fn init(app: &AppWindow, settings: Rc<RefCell<Settings>>) {
    let (saved, maximized) = {
        let s = settings.borrow();
        (s.window_size, s.window_maximized)
    };
    SETTINGS.with(|s| *s.borrow_mut() = Some(settings));
    restore(app.as_weak(), saved, maximized);
}

/// Pone el tamaño y centra la ventana. Si la ventana todavía no existe, reintenta enseguida.
fn restore(weak: slint::Weak<AppWindow>, saved: Option<(f64, f64)>, maximized: bool) {
    let Some(app) = weak.upgrade() else { return };
    let done = app.window().with_winit_window(|window| {
        let Some(monitor) = window
            .current_monitor()
            .or_else(|| window.primary_monitor())
        else {
            return;
        };
        let scale = monitor.scale_factor();
        let screen: LogicalSize<f64> = monitor.size().to_logical(scale);
        let (width, height) = initial_size((screen.width, screen.height), saved);
        REQUESTED.with(|r| r.set(Some((width, height))));
        let _ = window.request_inner_size(LogicalSize::new(width, height));
        // Centrada en el monitor (en píxeles físicos, como los da winit).
        let size: PhysicalSize<f64> = LogicalSize::new(width, height).to_physical(scale);
        let origin = monitor.position();
        let x = origin.x as f64 + (monitor.size().width as f64 - size.width) / 2.0;
        let monitor_height = monitor.size().height as f64;
        let y = origin.y as f64 + (monitor_height - size.height) / 2.0 - monitor_height * RAISE;
        window.set_outer_position(PhysicalPosition::new(
            // El origen de un monitor puede ser negativo (a la izquierda o arriba del principal).
            x.max(origin.x as f64),
            y.max(origin.y as f64),
        ));
        if maximized {
            window.set_maximized(true);
        }
    });
    if done.is_none() {
        slint::Timer::single_shot(Duration::from_millis(10), move || {
            restore(weak, saved, maximized)
        });
    }
}

/// El tamaño con el que abre: el guardado si entra en la pantalla; si no, una parte del
/// monitor, sin bajar del tamaño de siempre (si entra) ni pasar una proporción muy ancha.
fn initial_size(screen: (f64, f64), saved: Option<(f64, f64)>) -> (f64, f64) {
    if let Some((w, h)) = saved {
        if w >= MIN.0 && h >= MIN.1 && w <= screen.0 && h <= screen.1 {
            return (w, h);
        }
    }
    let mut height = (screen.1 * HEIGHT_PART).max(DEFAULT.1.min(screen.1 * 0.95));
    let mut width = (screen.0 * WIDTH_PART).max(DEFAULT.0.min(screen.0 * 0.95));
    // En un monitor ultra ancho no conviene una ventana tan alargada.
    width = width.min(height * 1.8);
    height = height.max(MIN.1.min(screen.1));
    (width.round(), height.round())
}

/// Deja de guardar el tamaño (o vuelve a hacerlo): la ventana flotante es solo del momento.
pub fn pause(paused: bool) {
    PAUSED.with(|p| p.set(paused));
}

/// Anota el tamaño actual (en cada cambio de tamaño). No cuenta la pantalla completa del
/// reproductor.
pub fn track(window: &Window) {
    if PAUSED.with(Cell::get)
        || window.fullscreen().is_some()
        || window.is_minimized() == Some(true)
    {
        return;
    }
    let maximized = window.is_maximized();
    let size: LogicalSize<f64> = window.inner_size().to_logical(window.scale_factor());
    LAST.with(|last| {
        // Maximizada se guarda el tamaño de antes, para volver a él al des-maximizar.
        let (w, h) = match (maximized, last.get()) {
            (true, Some((w, h, _))) => (w, h),
            _ => (size.width.round(), size.height.round()),
        };
        last.set(Some((w, h, maximized)));
    });
    SAVE.with(|timer| timer.start(slint::TimerMode::SingleShot, SAVE_DELAY, save));
}

fn save() {
    let Some((width, height, maximized)) = LAST.with(Cell::get) else {
        return;
    };
    let requested = REQUESTED.with(Cell::get);
    if !maximized
        && requested.is_some_and(|(w, h)| (w - width).abs() <= 2.0 && (h - height).abs() <= 2.0)
    {
        return;
    }
    SETTINGS.with(|s| {
        if let Some(settings) = s.borrow().as_ref() {
            let Ok(mut settings) = settings.try_borrow_mut() else {
                return;
            };
            if settings.window_size != Some((width, height))
                || settings.window_maximized != maximized
            {
                settings.window_size = Some((width, height));
                settings.window_maximized = maximized;
                let _ = settings.save();
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_from_screen() {
        // Monitor de 27" a 1440p: bastante más grande que 1280 × 820.
        assert_eq!(initial_size((2560.0, 1440.0), None), (1741.0, 1066.0));
        // Notebook (1512 × 982 lógicos en una MacBook Pro de 14").
        let (w, h) = initial_size((1512.0, 982.0), None);
        assert!((1280.0..=1512.0).contains(&w) && (820.0..=982.0).contains(&h));
        // Ultra ancho: no tan alargada.
        let (w, h) = initial_size((3440.0, 1440.0), None);
        assert!(w <= h * 1.8);
        // El tamaño guardado se respeta si entra; si no, se recalcula.
        assert_eq!(
            initial_size((2560.0, 1440.0), Some((1500.0, 900.0))),
            (1500.0, 900.0)
        );
        assert_eq!(
            initial_size((1512.0, 982.0), Some((2400.0, 1300.0))).0,
            1280.0_f64.max(1512.0 * WIDTH_PART).round()
        );
    }
}
