//! Quién puede entrar desde el navegador: un PIN, un límite de intentos y las sesiones abiertas.
//! Se guarda en `rustream-web.json`, que no va en la copia de seguridad.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const FILE: &str = "rustream-web.json";
const PIN_DIGITS: usize = 6;
/// Intentos fallidos seguidos antes de hacer esperar.
const FREE_TRIES: u32 = 5;
/// La primera espera; cada intento fallido de más la duplica, hasta [`MAX_WAIT`]. Es una sola
/// cuenta para todos los equipos: así no sirve probar desde varios a la vez. Los que ya entraron
/// siguen sin problema.
const FIRST_WAIT: Duration = Duration::from_secs(30);
const MAX_WAIT: Duration = Duration::from_secs(15 * 60);
/// Equipos que quedan con la sesión abierta; al pasarse, se olvida el que entró hace más.
const MAX_SESSIONS: usize = 10;

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    enabled: bool,
    pin: String,
    /// SHA-256 de la clave de cada sesión: con el archivo solo no se puede entrar.
    sessions: Vec<String>,
}

pub struct Access {
    saved: Saved,
    path: PathBuf,
    failures: u32,
    blocked_until: Option<Instant>,
}

#[derive(Debug, PartialEq)]
pub enum Denied {
    Wrong,
    /// Hay que esperar esto antes de volver a probar.
    Wait(Duration),
}

impl Access {
    pub fn load(data_dir: &std::path::Path) -> Self {
        let path = data_dir.join(FILE);
        let saved = std::fs::read(&path)
            .ok()
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default();
        let mut access = Self {
            saved,
            path,
            failures: 0,
            blocked_until: None,
        };
        let pin = &access.saved.pin;
        if pin.len() != PIN_DIGITS || !pin.bytes().all(|b| b.is_ascii_digit()) {
            access.saved.pin = random_pin();
            access.saved.sessions.clear();
        }
        access
    }

    pub fn enabled(&self) -> bool {
        self.saved.enabled
    }

    pub fn set_enabled(&mut self, on: bool) -> std::io::Result<()> {
        self.saved.enabled = on;
        self.save()
    }

    pub fn pin(&self) -> &str {
        &self.saved.pin
    }

    /// Cambia el PIN y cierra todas las sesiones.
    pub fn renew(&mut self) -> std::io::Result<()> {
        self.saved.pin = random_pin();
        self.saved.sessions.clear();
        self.failures = 0;
        self.blocked_until = None;
        self.save()
    }

    /// Entra con el PIN: devuelve la clave de la sesión nueva.
    pub fn enter(&mut self, pin: &str, now: Instant) -> Result<String, Denied> {
        if let Some(left) = self
            .blocked_until
            .and_then(|until| until.checked_duration_since(now))
            .filter(|left| !left.is_zero())
        {
            return Err(Denied::Wait(left));
        }
        if !same(pin.as_bytes(), self.saved.pin.as_bytes()) {
            self.failures += 1;
            let Some(extra) = self.failures.checked_sub(FREE_TRIES) else {
                return Err(Denied::Wrong);
            };
            let wait = FIRST_WAIT.saturating_mul(1 << extra.min(10)).min(MAX_WAIT);
            self.blocked_until = Some(now + wait);
            return Err(Denied::Wait(wait));
        }
        self.failures = 0;
        self.blocked_until = None;
        let key = random_key();
        self.saved.sessions.push(hash(&key));
        let extra = self.saved.sessions.len().saturating_sub(MAX_SESSIONS);
        self.saved.sessions.drain(..extra);
        self.save_or_log();
        Ok(key)
    }

    pub fn is_open(&self, key: &str) -> bool {
        self.saved.sessions.contains(&hash(key))
    }

    pub fn leave(&mut self, key: &str) {
        let hash = hash(key);
        self.saved.sessions.retain(|s| *s != hash);
        self.save_or_log();
    }

    fn save_or_log(&self) {
        if let Err(error) = self.save() {
            eprintln!("[web] no se pudo guardar el acceso: {error}");
        }
    }

    fn save(&self) -> std::io::Result<()> {
        let tmp = self.path.with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(&self.saved)?)?;
        std::fs::rename(&tmp, &self.path)
    }
}

/// Compara sin cortar en la primera diferencia, para no dar pistas por el tiempo que tarda.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |n, (a, b)| n | (a ^ b)) == 0
}

fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).expect("no hay fuente de números al azar");
    bytes
}

fn random_pin() -> String {
    // 64 bits: lo que se desvía al reducirlo a un millón no se nota.
    let number = u64::from_be_bytes(random()) % 10u64.pow(PIN_DIGITS as u32);
    format!("{number:0PIN_DIGITS$}")
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn random_key() -> String {
    hex(&random::<32>())
}

fn hash(key: &str) -> String {
    hex(&Sha256::digest(key.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn access(name: &str) -> (Access, PathBuf) {
        let dir = std::env::temp_dir().join(format!("rustream-web-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        (Access::load(&dir), dir)
    }

    #[test]
    fn sessions_survive_a_restart_but_not_a_new_pin() {
        let (mut access, dir) = access("sessions");
        assert!(!access.enabled());
        let pin = access.pin().to_string();
        let key = access.enter(&pin, Instant::now()).unwrap();
        assert!(access.is_open(&key) && !access.is_open("") && !access.is_open(&pin));
        // La clave no queda en el archivo.
        assert!(!std::fs::read_to_string(dir.join(FILE))
            .unwrap()
            .contains(&key));
        let mut again = Access::load(&dir);
        assert_eq!(again.pin(), pin);
        assert!(again.is_open(&key));
        again.renew().unwrap();
        assert!(!Access::load(&dir).is_open(&key));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn wrong_pins_have_to_wait() {
        let (mut access, dir) = access("wait");
        let pin = access.pin().to_string();
        let wrong = if pin == "000000" { "000001" } else { "000000" };
        let mut now = Instant::now();
        for _ in 1..FREE_TRIES {
            assert_eq!(access.enter(wrong, now), Err(Denied::Wrong));
        }
        assert_eq!(access.enter(wrong, now), Err(Denied::Wait(FIRST_WAIT)));
        // Mientras tanto no entra ni el correcto.
        assert_eq!(access.enter(&pin, now), Err(Denied::Wait(FIRST_WAIT)));
        now += FIRST_WAIT;
        assert_eq!(access.enter(wrong, now), Err(Denied::Wait(FIRST_WAIT * 2)));
        for _ in 0..20 {
            now += MAX_WAIT;
            assert!(access.enter(wrong, now).is_err());
        }
        assert_eq!(access.enter(wrong, now), Err(Denied::Wait(MAX_WAIT)));
        now += MAX_WAIT;
        assert!(access.enter(&pin, now).is_ok());
        assert_eq!(access.enter(wrong, now), Err(Denied::Wrong));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn old_sessions_are_forgotten() {
        let (mut access, dir) = access("old");
        let pin = access.pin().to_string();
        let keys: Vec<String> = (0..=MAX_SESSIONS)
            .map(|_| access.enter(&pin, Instant::now()).unwrap())
            .collect();
        assert!(!access.is_open(&keys[0]) && access.is_open(&keys[1]));
        access.leave(&keys[1]);
        assert!(!access.is_open(&keys[1]) && access.is_open(&keys[2]));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
