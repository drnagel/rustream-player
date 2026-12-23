//! Eventos de winit que Slint no maneja: los archivos que se sueltan sobre la ventana y los
//! botones extra del mouse: atrás y adelante (los de los costados) navegan por el
//! historial, y el del medio desplaza la página.
//!
//! Desplazamiento con el botón del medio: mientras se mantiene apretado, la página se mueve
//! hacia donde se aleja el mouse, más rápido cuanto más lejos (como en los navegadores). Un clic
//! corto con el botón del medio deja el modo prendido hasta el próximo clic.
//!
//! Slint no tiene esto, así que se miran los eventos de winit y se le mandan a Slint eventos de
//! rueda en el punto donde se apretó el botón: así se mueve la lista que está debajo.
//!
//! Mientras el modo está prendido no se le pasa a Slint el movimiento del mouse y, después de
//! cada evento de rueda (Slint manda solo un movimiento sintético para actualizar `has-hover`),
//! se le avisa que el mouse salió de la ventana: así nada se marca al pasar por arriba.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use slint::platform::WindowEvent;
use slint::winit_030::winit::event::{ElementState, MouseButton, WindowEvent as WinitEvent};
use slint::winit_030::winit::window::CursorIcon;
use slint::winit_030::{EventResult, WinitWindowAccessor};
use slint::{ComponentHandle, LogicalPosition};

use crate::{history, AppWindow};

/// Distancia (en píxeles) que hay que alejarse antes de que empiece a moverse.
const DEAD_ZONE: f32 = 10.0;
/// Píxeles que se mueve por cada cuadro, por cada píxel de distancia.
const SPEED: f32 = 0.12;
/// Página del reproductor: ahí no se usa.
const PLAYER_PAGE: i32 = 2;

#[derive(Default)]
struct State {
    cursor: LogicalPosition,
    /// Dónde se apretó el botón; `None` si el modo está apagado.
    origin: Option<LogicalPosition>,
    /// Cuándo se apretó el botón del medio (para distinguir un clic corto).
    pressed_at: Option<Instant>,
}

/// Un clic más corto que esto, sin mover el mouse, deja el modo prendido.
const CLICK: Duration = Duration::from_millis(300);

/// Activa el desplazamiento con el botón del medio en la ventana principal.
pub fn install(app: &AppWindow) {
    let state = Rc::new(RefCell::new(State::default()));
    // Solo corre con el modo prendido: si no, despertaría al procesador 60 veces por segundo.
    let timer = Rc::new(slint::Timer::default());

    let weak = app.as_weak();
    let events = state.clone();
    app.window().on_winit_window_event(move |window, event| {
        let mut state = events.borrow_mut();
        match event {
            WinitEvent::CursorMoved { position, .. } => {
                // A la escala de Slint (que incluye el zoom de la interfaz).
                let position = position.to_logical::<f32>(f64::from(window.scale_factor()));
                state.cursor = LogicalPosition::new(position.x, position.y);
                if state.origin.is_some() {
                    EventResult::PreventDefault
                } else {
                    EventResult::Propagate
                }
            }
            WinitEvent::MouseInput {
                button,
                state: pressed,
                ..
            } => {
                let pressed = *pressed == ElementState::Pressed;
                // Con el modo prendido, cualquier clic lo apaga (y no hace nada más).
                if pressed && state.origin.is_some() && state.pressed_at.is_none() {
                    state.origin = None;
                    set_cursor(window, None);
                    return EventResult::PreventDefault;
                }
                if matches!(button, MouseButton::Back | MouseButton::Forward) {
                    if pressed {
                        let back = *button == MouseButton::Back;
                        let weak = weak.clone();
                        // Fuera de este evento: navegar abre pantallas y toca el estado de Slint.
                        slint::Timer::single_shot(Duration::ZERO, move || {
                            if let Some(app) = weak.upgrade() {
                                if back {
                                    history::back(&app);
                                } else {
                                    history::forward(&app);
                                }
                            }
                        });
                    }
                    return EventResult::PreventDefault;
                }
                if *button != MouseButton::Middle {
                    return EventResult::Propagate;
                }
                let on_player = weak
                    .upgrade()
                    .is_some_and(|app| app.get_page() == PLAYER_PAGE);
                if pressed && !on_player {
                    state.origin = Some(state.cursor);
                    state.pressed_at = Some(Instant::now());
                    scroll(&timer, events.clone(), weak.clone());
                    set_cursor(window, Some(CursorIcon::AllScroll));
                    clear_hover(&weak);
                } else if let Some(at) = state.pressed_at.take() {
                    let still = state.origin.is_some_and(|o| {
                        (state.cursor.x - o.x).abs() < DEAD_ZONE
                            && (state.cursor.y - o.y).abs() < DEAD_ZONE
                    });
                    if !(still && at.elapsed() < CLICK) {
                        state.origin = None;
                        set_cursor(window, None);
                    }
                }
                EventResult::PreventDefault
            }
            // Un archivo que se arrastra desde el Finder o el Explorador.
            WinitEvent::HoveredFile(_) => {
                set_dropping(&weak, true);
                EventResult::Propagate
            }
            WinitEvent::HoveredFileCancelled => {
                set_dropping(&weak, false);
                EventResult::Propagate
            }
            WinitEvent::DroppedFile(path) => {
                set_dropping(&weak, false);
                let (weak, path) = (weak.clone(), path.to_string_lossy().into_owned());
                slint::Timer::single_shot(Duration::ZERO, move || {
                    if let Some(app) = weak.upgrade() {
                        app.invoke_drop_file(path.into());
                    }
                });
                EventResult::Propagate
            }
            WinitEvent::Resized(_) => {
                window.with_winit_window(crate::window_size::track);
                EventResult::Propagate
            }
            // El sistema cambió la escala (otra pantalla): Slint la aplica sin el zoom.
            WinitEvent::ScaleFactorChanged { .. } => {
                let weak = weak.clone();
                slint::Timer::single_shot(Duration::ZERO, move || crate::zoom::apply(weak));
                EventResult::Propagate
            }
            WinitEvent::Focused(false) | WinitEvent::CursorLeft { .. } => {
                state.pressed_at = None;
                if state.origin.take().is_some() {
                    set_cursor(window, None);
                }
                EventResult::Propagate
            }
            _ => EventResult::Propagate,
        }
    });
}

/// Desplaza la página en cada cuadro hasta que el modo se apaga.
fn scroll(timer: &Rc<slint::Timer>, state: Rc<RefCell<State>>, weak: slint::Weak<AppWindow>) {
    let own = Rc::downgrade(timer);
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(16),
        move || {
            let state = state.borrow();
            let Some(origin) = state.origin else {
                if let Some(timer) = own.upgrade() {
                    timer.stop();
                }
                return;
            };
            let Some(app) = weak.upgrade() else {
                return;
            };
            let speed = |distance: f32| {
                let away = distance.abs() - DEAD_ZONE;
                if away <= 0.0 {
                    0.0
                } else {
                    // Alejarse hacia abajo baja la página: la rueda lo hace con valores negativos.
                    -distance.signum() * away * SPEED
                }
            };
            let delta_x = speed(state.cursor.x - origin.x);
            let delta_y = speed(state.cursor.y - origin.y);
            if delta_x != 0.0 || delta_y != 0.0 {
                let _ = app
                    .window()
                    .dispatch_event_with_result(WindowEvent::PointerScrolled {
                        position: origin,
                        delta_x,
                        delta_y,
                    });
                let _ = app
                    .window()
                    .dispatch_event_with_result(WindowEvent::PointerExited);
            }
        },
    );
}

/// Le dice a Slint que el mouse salió de la ventana, para apagar el `has-hover` de todo. Fuera
/// del evento de winit, porque toca el estado de Slint.
fn clear_hover(weak: &slint::Weak<AppWindow>) {
    let weak = weak.clone();
    slint::Timer::single_shot(Duration::ZERO, move || {
        if let Some(app) = weak.upgrade() {
            let _ = app
                .window()
                .dispatch_event_with_result(WindowEvent::PointerExited);
        }
    });
}

/// Muestra u oculta "Soltá el archivo para abrirlo".
fn set_dropping(weak: &slint::Weak<AppWindow>, dropping: bool) {
    let weak = weak.clone();
    slint::Timer::single_shot(Duration::ZERO, move || {
        if let Some(app) = weak.upgrade() {
            app.set_dropping(dropping);
        }
    });
}

fn set_cursor(window: &slint::Window, icon: Option<CursorIcon>) {
    window.with_winit_window(|w| {
        w.set_cursor(icon.unwrap_or_default());
    });
}
