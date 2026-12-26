//! Mantener la pantalla encendida mientras se reproduce un video. Dura lo que dure el valor
//! [`Awake`]: al soltarlo, el sistema vuelve a apagar la pantalla cuando corresponda.

/// Pide que no se apague la pantalla ni se suspenda la computadora.
pub struct Awake {
    _platform: platform::Hold,
}

impl Awake {
    pub fn new() -> Option<Awake> {
        Some(Awake {
            _platform: platform::hold(true)?,
        })
    }

    /// Solo que no se suspenda: la pantalla se puede apagar. Es para cuando se mira desde otro
    /// dispositivo.
    pub fn computer_only() -> Option<Awake> {
        Some(Awake {
            _platform: platform::hold(false)?,
        })
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use objc2_foundation::NSString;
    use std::ffi::c_void;

    #[link(name = "IOKit", kind = "framework")]
    extern "C" {
        fn IOPMAssertionCreateWithName(
            kind: *const c_void,
            level: u32,
            name: *const c_void,
            id: *mut u32,
        ) -> i32;
        fn IOPMAssertionRelease(id: u32) -> i32;
    }
    /// `kIOPMAssertionLevelOn`
    const LEVEL_ON: u32 = 255;

    pub struct Hold(u32);

    pub fn hold(screen: bool) -> Option<Hold> {
        // NSString y CFString son intercambiables ("toll-free bridged").
        let kind = NSString::from_str(if screen {
            "PreventUserIdleDisplaySleep"
        } else {
            "PreventUserIdleSystemSleep"
        });
        let name = NSString::from_str("Rustream Player: video");
        let as_cf = |s: &NSString| s as *const NSString as *const c_void;
        let mut id = 0;
        // SAFETY: las cadenas viven durante la llamada, que las copia.
        let result =
            unsafe { IOPMAssertionCreateWithName(as_cf(&kind), LEVEL_ON, as_cf(&name), &mut id) };
        (result == 0).then_some(Hold(id))
    }

    impl Drop for Hold {
        fn drop(&mut self) {
            // SAFETY: el id lo dio `IOPMAssertionCreateWithName` y se suelta una sola vez.
            unsafe { IOPMAssertionRelease(self.0) };
        }
    }
}

#[cfg(target_os = "windows")]
mod platform {
    use std::cell::Cell;
    use std::marker::PhantomData;

    #[link(name = "kernel32")]
    extern "system" {
        fn SetThreadExecutionState(flags: u32) -> u32;
    }
    const CONTINUOUS: u32 = 0x8000_0000;
    const SYSTEM_REQUIRED: u32 = 1;
    const DISPLAY_REQUIRED: u32 = 2;

    thread_local! {
        /// Cuántos pedidos hay en pie: todos y los que incluyen la pantalla. Windows guarda uno
        /// solo por hilo, así que soltar uno no puede borrar los demás.
        static HOLDS: Cell<(u32, u32)> = const { Cell::new((0, 0)) };
    }

    /// El pedido es del hilo que lo hace: siempre el de la interfaz (por eso no es `Send`).
    pub struct Hold {
        screen: bool,
        _thread: PhantomData<*const ()>,
    }

    fn apply() -> bool {
        let flags = match HOLDS.get() {
            (0, _) => CONTINUOUS,
            (_, 0) => CONTINUOUS | SYSTEM_REQUIRED,
            _ => CONTINUOUS | SYSTEM_REQUIRED | DISPLAY_REQUIRED,
        };
        // SAFETY: solo cambia un indicador del hilo actual.
        unsafe { SetThreadExecutionState(flags) != 0 }
    }

    pub fn hold(screen: bool) -> Option<Hold> {
        let (all, screens) = HOLDS.get();
        HOLDS.set((all + 1, screens + u32::from(screen)));
        // Si falla, al soltarlo se descuenta.
        let hold = Hold {
            screen,
            _thread: PhantomData,
        };
        apply().then_some(hold)
    }

    impl Drop for Hold {
        fn drop(&mut self) {
            let (all, screens) = HOLDS.get();
            HOLDS.set((all - 1, screens - u32::from(self.screen)));
            apply();
        }
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use std::sync::mpsc::{channel, Sender};

    /// Al soltarlo se cierra el canal, el hilo termina y con él la conexión: el escritorio
    /// olvida el pedido cuando se desconecta quien lo hizo.
    pub struct Hold(#[allow(dead_code)] Sender<()>);

    pub fn hold(_screen: bool) -> Option<Hold> {
        let (tx, rx) = channel::<()>();
        // En otro hilo: si no hay un escritorio que responda, la interfaz no espera.
        std::thread::spawn(move || {
            let connection = match inhibit() {
                Ok(connection) => connection,
                Err(error) => {
                    eprintln!("[pantalla] no se pudo mantener encendida: {error}");
                    return;
                }
            };
            let _ = rx.recv();
            drop(connection);
        });
        Some(Hold(tx))
    }

    fn inhibit() -> zbus::Result<zbus::blocking::Connection> {
        let connection = zbus::blocking::Connection::session()?;
        connection.call_method(
            Some("org.freedesktop.ScreenSaver"),
            "/org/freedesktop/ScreenSaver",
            Some("org.freedesktop.ScreenSaver"),
            "Inhibit",
            &("Rustream Player", "video"),
        )?;
        Ok(connection)
    }
}
