//! Las partículas de la página web de Rustream.
//!
//! Rust calcula dónde va cada una y JavaScript solo las dibuja con WebGL, leyendo directamente
//! esta memoria: `x, y, tamaño, color` por partícula. Las formas son el logo, las corrientes de
//! video y un túnel; al bajar por la página, una se transforma en la otra.

use std::cell::RefCell;
use std::f32::consts::TAU;

/// Valores por partícula en la salida.
const STRIDE: usize = 4;
const MAX: usize = 40_000;

#[derive(Clone, Copy)]
struct Particle {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    /// Números al azar propios, de 0 a 1: le dan su lugar en cada forma.
    a: f32,
    b: f32,
    c: f32,
}

#[derive(Default)]
struct World {
    particles: Vec<Particle>,
    out: Vec<f32>,
}

thread_local! {
    static WORLD: RefCell<World> = RefCell::default();
}

/// Generador xorshift: alcanza para repartir puntos.
struct Random(u32);

impl Random {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / (1u32 << 24) as f32
    }
}

/// Un punto de una forma: posición (el alto de la pantalla va de -1 a 1), tamaño y color de 0 a 1.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Spot {
    x: f32,
    y: f32,
    size: f32,
    hue: f32,
}

impl Spot {
    fn blend(self, other: Spot, t: f32) -> Spot {
        let mix = |a: f32, b: f32| a + (b - a) * t;
        Spot {
            x: mix(self.x, other.x),
            y: mix(self.y, other.y),
            size: mix(self.size, other.size),
            hue: mix(self.hue, other.hue),
        }
    }
}

/// El logo: el triángulo de reproducir, el aro grueso y las ondas, que giran y laten.
fn logo(p: &Particle, time: f32) -> Spot {
    if p.a < 0.16 {
        // Triángulo relleno, con las tres puntas a la misma distancia del centro.
        let (mut u, mut v) = (p.b, p.c);
        if u + v > 1.0 {
            (u, v) = (1.0 - u, 1.0 - v);
        }
        let corner = |k: f32| (0.25 * (TAU * k / 3.0).cos(), 0.25 * (TAU * k / 3.0).sin());
        let ((ax, ay), (bx, by), (cx, cy)) = (corner(0.0), corner(1.0), corner(2.0));
        return Spot {
            x: ax + (bx - ax) * u + (cx - ax) * v,
            y: ay + (by - ay) * u + (cy - ay) * v,
            size: 1.1,
            hue: 1.0,
        };
    }
    let (radius, size) = if p.a < 0.56 {
        (0.40 + 0.13 * p.c, 1.0)
    } else {
        let wave = ((p.a - 0.56) / 0.44 * 6.0).floor().min(5.0);
        let beat = 0.012 * (time * 1.6 - wave * 0.7).sin();
        (0.61 + 0.085 * wave + beat + 0.006 * p.c, 0.95 - 0.09 * wave)
    };
    let turn = if p.a < 0.56 {
        0.05
    } else {
        0.12 * (1.0 - p.a) + 0.02
    };
    let angle = TAU * p.b + time * turn;
    let y = radius * angle.sin();
    Spot {
        x: radius * angle.cos(),
        y,
        size,
        // Verde agua arriba, azul abajo, como el ícono.
        hue: 0.25 - 0.25 * (y / radius),
    }
}

/// Cintas que cruzan la pantalla de lado a lado, como muchas corrientes de video a la vez.
fn streams(p: &Particle, time: f32, aspect: f32) -> Spot {
    let band = (p.a * 9.0).floor();
    let along = (p.b + time * (0.018 + 0.005 * band)).fract();
    let x = (along * 2.4 - 1.2) * aspect;
    let phase = band * 0.9 + time * 0.35;
    let base = (band - 4.0) * 0.2;
    let y = base + 0.2 * (x * 1.5 + phase).sin() + 0.09 * (x * 3.1 - phase * 1.7).cos();
    let spread = (p.c - 0.5) * (0.07 + 0.06 * (x * 2.0 + phase).sin().abs());
    Spot {
        x,
        y: y + spread,
        size: 0.7 + 0.8 * p.c,
        hue: 0.05 + 0.85 * (band / 8.0),
    }
}

/// Un túnel de luces que vienen hacia quien mira.
fn tunnel(p: &Particle, time: f32) -> Spot {
    let depth = 1.0 - (p.a + time * 0.07).fract();
    let near = 1.0 / (0.06 + depth * 1.6);
    let angle = TAU * p.b + depth * 1.4 + time * 0.05;
    let radius = (0.16 + 0.16 * p.c) * near;
    Spot {
        x: radius * angle.cos(),
        y: radius * angle.sin(),
        size: (0.3 * near).min(3.0),
        hue: 0.45 + 0.45 * p.c,
    }
}

fn shape(number: u32, p: &Particle, time: f32, aspect: f32) -> Spot {
    match number {
        0 => logo(p, time),
        1 => streams(p, time, aspect),
        _ => tunnel(p, time),
    }
}

/// Lo que cambia en cada cuadro.
pub struct Frame {
    pub time: f32,
    pub step: f32,
    pub aspect: f32,
    /// Forma actual, la siguiente y cuánto falta para llegar (0 a 1).
    pub from: u32,
    pub to: u32,
    pub mix: f32,
    /// Centro y tamaño del dibujo.
    pub center: (f32, f32),
    pub scale: f32,
    /// El puntero empuja; lejos de la pantalla no hace nada.
    pub pointer: (f32, f32),
}

impl World {
    fn start(&mut self, count: usize) {
        let mut random = Random(0x9e37_79b9);
        self.particles = (0..count.min(MAX))
            .map(|_| {
                let (a, b, c) = (random.next(), random.next(), random.next());
                Particle {
                    x: (b - 0.5) * 5.0,
                    y: (c - 0.5) * 4.0,
                    vx: 0.0,
                    vy: 0.0,
                    a,
                    b,
                    c,
                }
            })
            .collect();
        self.out = vec![0.0; self.particles.len() * STRIDE];
    }

    fn advance(&mut self, f: &Frame) {
        let step = f.step.clamp(0.0, 0.05);
        let drag = (-5.5 * step).exp();
        for (p, out) in self
            .particles
            .iter_mut()
            .zip(self.out.as_chunks_mut::<STRIDE>().0.iter_mut())
        {
            // Cada una sale en su momento: la forma se deshace en vez de deslizarse entera.
            let t = ((f.mix * 1.6 - 0.6 * p.c).clamp(0.0, 1.0)).powi(2);
            let mut spot = shape(f.from, p, f.time, f.aspect);
            if t > 0.0 {
                spot = spot.blend(shape(f.to, p, f.time, f.aspect), t);
            }
            let (goal_x, goal_y) = (spot.x * f.scale + f.center.0, spot.y * f.scale + f.center.1);
            let (dx, dy) = (goal_x - p.x, goal_y - p.y);
            if dx * dx > 2.0 * f.aspect * f.aspect {
                // Dio la vuelta por el borde: aparece del otro lado, no cruza la pantalla.
                (p.x, p.y) = (goal_x, goal_y);
            }
            let pull = 16.0 + 14.0 * p.b;
            p.vx += dx * pull * step;
            p.vy += dy * pull * step;
            let (away_x, away_y) = (p.x - f.pointer.0, p.y - f.pointer.1);
            let near = away_x * away_x + away_y * away_y;
            if near < 0.12 {
                let push = (0.12 - near) * 90.0 * step / (near.sqrt() + 0.04);
                p.vx += away_x * push;
                p.vy += away_y * push;
            }
            p.vx *= drag;
            p.vy *= drag;
            p.x += p.vx * step * 3.0;
            p.y += p.vy * step * 3.0;
            let speed = (p.vx * p.vx + p.vy * p.vy).sqrt();
            *out = [p.x, p.y, spot.size + speed.min(1.0) * 0.5, spot.hue];
        }
    }
}

/// Crea las partículas y devuelve dónde quedan sus datos.
#[no_mangle]
pub extern "C" fn start(count: usize) -> *const f32 {
    WORLD.with_borrow_mut(|world| {
        world.start(count);
        world.out.as_ptr()
    })
}

#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn frame(
    time: f32,
    step: f32,
    aspect: f32,
    from: u32,
    to: u32,
    mix: f32,
    center_x: f32,
    center_y: f32,
    scale: f32,
    pointer_x: f32,
    pointer_y: f32,
) {
    WORLD.with_borrow_mut(|world| {
        world.advance(&Frame {
            time,
            step,
            aspect,
            from,
            to,
            mix,
            center: (center_x, center_y),
            scale,
            pointer: (pointer_x, pointer_y),
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn still(from: u32) -> Frame {
        Frame {
            time: 0.0,
            step: 0.016,
            aspect: 1.6,
            from,
            to: from,
            mix: 0.0,
            center: (0.0, 0.0),
            scale: 1.0,
            pointer: (99.0, 99.0),
        }
    }

    #[test]
    fn settles_into_the_logo() {
        let mut world = World::default();
        world.start(3000);
        for _ in 0..600 {
            world.advance(&still(0));
        }
        for p in &world.particles {
            assert!(p.x.hypot(p.y) < 1.1, "{} {}", p.x, p.y);
        }
    }

    #[test]
    fn every_shape_stays_finite() {
        let mut world = World::default();
        world.start(2000);
        for n in 0..900 {
            let shape = n / 300;
            world.advance(&Frame {
                time: n as f32 * 0.016,
                to: (shape + 1).min(2),
                mix: (n % 300) as f32 / 300.0,
                pointer: (0.1, 0.0),
                ..still(shape)
            });
            assert!(world.out.iter().all(|v| v.is_finite()));
        }
    }

    #[test]
    fn count_is_limited() {
        let mut world = World::default();
        world.start(MAX * 2);
        assert_eq!(world.out.len(), MAX * STRIDE);
    }
}
