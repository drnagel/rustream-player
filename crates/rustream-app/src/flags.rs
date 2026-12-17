//! Banderas de los idiomas (fuentes, pistas de audio y subtítulos).
//!
//! La fuente de Slint no tiene emojis, así que las banderas se dibujan acá como SVG chiquitos y
//! simplificados (a 20 px no se ven los detalles). Se arman una sola vez por país y Slint las
//! rasteriza al tamaño en que se muestran: no hay archivos ni descargas.

use std::cell::RefCell;
use std::collections::HashMap;

use slint::Image;

/// El país de la bandera de un idioma (clave en inglés de `LANGUAGES` en `playback.rs` o de
/// `streams.rs`).
pub fn country_of_language(key: &str) -> Option<&'static str> {
    Some(match key {
        "English" => "gb",
        "Spanish" => "es",
        "Spanish (Latin America)" => "mx",
        "Portuguese" => "pt",
        "Portuguese (Brazil)" => "br",
        "French" => "fr",
        "German" => "de",
        "Italian" => "it",
        "Japanese" => "jp",
        "Korean" => "kr",
        "Chinese" => "cn",
        "Russian" => "ru",
        "Arabic" => "sa",
        "Dutch" => "nl",
        "Polish" => "pl",
        "Turkish" => "tr",
        "Swedish" => "se",
        "Norwegian" => "no",
        "Danish" => "dk",
        "Finnish" => "fi",
        "Czech" => "cz",
        "Hungarian" => "hu",
        "Hebrew" => "il",
        "Hindi" | "Tamil" | "Telugu" => "in",
        "Ukrainian" => "ua",
        "Catalan" => "cat",
        "Romanian" => "ro",
        "Greek" => "gr",
        "Vietnamese" => "vn",
        "Thai" => "th",
        "Indonesian" => "id",
        "Bulgarian" => "bg",
        "Latvian" => "lv",
        "Lithuanian" => "lt",
        "Estonian" => "ee",
        "Albanian" => "al",
        "Croatian" => "hr",
        "Serbian" => "rs",
        "Bosnian" => "ba",
        "Slovenian" => "si",
        "Slovak" => "sk",
        "Macedonian" => "mk",
        "Icelandic" => "is",
        "Persian" => "ir",
        "Malay" => "my",
        "Filipino" => "ph",
        "Bengali" => "bd",
        "Urdu" => "pk",
        "Galician" => "gal",
        "Basque" => "eus",
        "Georgian" => "ge",
        "Armenian" => "am",
        _ => return None,
    })
}

/// La bandera de un idioma, si se conoce.
pub fn of_language(key: &str) -> Option<Image> {
    country_of_language(key).and_then(image)
}

thread_local! {
    static CACHE: RefCell<HashMap<&'static str, Image>> = RefCell::new(HashMap::new());
}

/// La imagen de una bandera (código de [`country_of_language`]), guardada para reusarla.
pub fn image(country: &'static str) -> Option<Image> {
    if let Some(image) = CACHE.with(|c| c.borrow().get(country).cloned()) {
        return Some(image);
    }
    let image = Image::load_from_svg_data(svg(country)?.as_bytes()).ok()?;
    CACHE.with(|c| c.borrow_mut().insert(country, image.clone()));
    Some(image)
}

// Las banderas miden 30 × 20 (3:2); se recortan con las esquinas redondeadas.
const W: f32 = 30.0;
const H: f32 = 20.0;

fn rect(x: f32, y: f32, w: f32, h: f32, color: &str) -> String {
    format!(r#"<rect x="{x}" y="{y}" width="{w}" height="{h}" fill="{color}"/>"#)
}

/// Franjas horizontales con proporciones.
fn horizontal(stripes: &[(&str, f32)]) -> String {
    let total: f32 = stripes.iter().map(|(_, w)| w).sum();
    let mut y = 0.0;
    let mut out = String::new();
    for (color, weight) in stripes {
        let h = H * weight / total;
        // Un poco de solapamiento para que no quede una línea entre franjas.
        out += &rect(0.0, y, W, h + 0.3, color);
        y += h;
    }
    out
}

fn h(colors: &[&str]) -> String {
    horizontal(&colors.iter().map(|c| (*c, 1.0)).collect::<Vec<_>>())
}

fn v(colors: &[&str]) -> String {
    let w = W / colors.len() as f32;
    colors
        .iter()
        .enumerate()
        .map(|(i, c)| rect(i as f32 * w, 0.0, w + 0.3, H, c))
        .collect()
}

/// Cruz nórdica: fondo, cruz y, opcionalmente, una cruz más fina adentro.
fn nordic(bg: &str, cross: &str, inner: Option<&str>) -> String {
    let mut out = rect(0.0, 0.0, W, H, bg);
    out += &rect(8.0, 0.0, 5.0, H, cross);
    out += &rect(0.0, 7.5, W, 5.0, cross);
    if let Some(inner) = inner {
        out += &rect(9.25, 0.0, 2.5, H, inner);
        out += &rect(0.0, 8.75, W, 2.5, inner);
    }
    out
}

fn circle(cx: f32, cy: f32, r: f32, color: &str) -> String {
    format!(r#"<circle cx="{cx}" cy="{cy}" r="{r}" fill="{color}"/>"#)
}

fn polygon(points: &str, color: &str) -> String {
    format!(r#"<polygon points="{points}" fill="{color}"/>"#)
}

/// Estrella de cinco puntas.
fn star(cx: f32, cy: f32, r: f32, color: &str) -> String {
    let points: Vec<String> = (0..10)
        .map(|i| {
            let radius = if i % 2 == 0 { r } else { r * 0.4 };
            let angle = std::f32::consts::PI * (i as f32 / 5.0 - 0.5);
            format!(
                "{:.2},{:.2}",
                cx + radius * angle.cos(),
                cy + radius * angle.sin()
            )
        })
        .collect();
    polygon(&points.join(" "), color)
}

/// El dibujo de cada bandera.
fn body(country: &str) -> Option<String> {
    Some(match country {
        "gb" => {
            let mut s = rect(0.0, 0.0, W, H, "#012169");
            s += r##"<path d="M0,0 L30,20 M30,0 L0,20" stroke="#fff" stroke-width="4"/>"##;
            s += r##"<path d="M0,0 L30,20 M30,0 L0,20" stroke="#c8102e" stroke-width="1.4"/>"##;
            s += &rect(12.0, 0.0, 6.0, H, "#fff");
            s += &rect(0.0, 7.0, W, 6.0, "#fff");
            s += &rect(13.2, 0.0, 3.6, H, "#c8102e");
            s += &rect(0.0, 8.2, W, 3.6, "#c8102e");
            s
        }
        "es" => horizontal(&[("#aa151b", 1.0), ("#f1bf00", 2.0), ("#aa151b", 1.0)]),
        "mx" => v(&["#006847", "#ffffff", "#ce1126"]) + &circle(15.0, 10.0, 2.6, "#8c5a2b"),
        "pt" => {
            rect(0.0, 0.0, 12.0, H, "#006600")
                + &rect(12.0, 0.0, 18.0, H, "#ff0000")
                + &circle(12.0, 10.0, 4.2, "#ffcc00")
                + &circle(12.0, 10.0, 2.6, "#ff0000")
        }
        "br" => {
            rect(0.0, 0.0, W, H, "#009c3b")
                + &polygon("15,2.2 27.5,10 15,17.8 2.5,10", "#ffdf00")
                + &circle(15.0, 10.0, 4.6, "#002776")
        }
        "fr" => v(&["#0055a4", "#ffffff", "#ef4135"]),
        "de" => h(&["#000000", "#dd0000", "#ffce00"]),
        "it" => v(&["#009246", "#ffffff", "#ce2b37"]),
        "jp" => rect(0.0, 0.0, W, H, "#ffffff") + &circle(15.0, 10.0, 6.0, "#bc002d"),
        "kr" => {
            let mut s = rect(0.0, 0.0, W, H, "#ffffff");
            s += r##"<path d="M10,10 A5,5 0 0 1 20,10 Z" fill="#cd2e3a"/>"##;
            s += r##"<path d="M10,10 A5,5 0 0 0 20,10 Z" fill="#0047a0"/>"##;
            for (x, y) in [(4.0, 3.0), (22.5, 3.0), (4.0, 14.5), (22.5, 14.5)] {
                s += &rect(x, y, 3.5, 2.5, "#000000");
            }
            s
        }
        "cn" => {
            let mut s = rect(0.0, 0.0, W, H, "#de2910") + &star(5.5, 5.5, 3.6, "#ffde00");
            for (x, y) in [(10.5, 2.2), (12.3, 4.4), (12.3, 7.2), (10.5, 9.2)] {
                s += &star(x, y, 1.1, "#ffde00");
            }
            s
        }
        "ru" => h(&["#ffffff", "#0039a6", "#d52b1e"]),
        "sa" => {
            rect(0.0, 0.0, W, H, "#006c35")
                + &rect(7.0, 6.0, 16.0, 3.4, "#ffffff")
                + &rect(8.0, 13.0, 14.0, 1.2, "#ffffff")
        }
        "nl" => h(&["#ae1c28", "#ffffff", "#21468b"]),
        "pl" => h(&["#ffffff", "#dc143c"]),
        "tr" => {
            rect(0.0, 0.0, W, H, "#e30a17")
                + &circle(11.5, 10.0, 5.0, "#ffffff")
                + &circle(12.8, 10.0, 4.0, "#e30a17")
                + &star(18.5, 10.0, 2.4, "#ffffff")
        }
        "se" => nordic("#006aa7", "#fecc00", None),
        "no" => nordic("#ba0c2f", "#ffffff", Some("#00205b")),
        "dk" => {
            rect(0.0, 0.0, W, H, "#c8102e")
                + &rect(9.0, 0.0, 3.5, H, "#ffffff")
                + &rect(0.0, 8.25, W, 3.5, "#ffffff")
        }
        "fi" => {
            rect(0.0, 0.0, W, H, "#ffffff")
                + &rect(8.0, 0.0, 5.5, H, "#002f6c")
                + &rect(0.0, 7.25, W, 5.5, "#002f6c")
        }
        "is" => nordic("#02529c", "#ffffff", Some("#dc1e35")),
        "cz" => h(&["#ffffff", "#d7141a"]) + &polygon("0,0 14,10 0,20", "#11457e"),
        "hu" => h(&["#ce2939", "#ffffff", "#477050"]),
        "il" => {
            let mut s = rect(0.0, 0.0, W, H, "#ffffff");
            s += &rect(0.0, 2.0, W, 2.6, "#0038b8");
            s += &rect(0.0, 15.4, W, 2.6, "#0038b8");
            s += r##"<path d="M15,6 L18.2,11.6 L11.8,11.6 Z M15,14 L11.8,8.4 L18.2,8.4 Z" fill="none" stroke="#0038b8" stroke-width="0.9"/>"##;
            s
        }
        "in" => {
            h(&["#ff9933", "#ffffff", "#138808"])
                + r##"<circle cx="15" cy="10" r="2.4" fill="none" stroke="#000080" stroke-width="0.8"/>"##
        }
        "ua" => h(&["#0057b7", "#ffd700"]),
        "cat" => {
            let mut s = rect(0.0, 0.0, W, H, "#fcdd09");
            for i in 0..4 {
                s += &rect(
                    0.0,
                    20.0 / 9.0 * (1 + 2 * i) as f32,
                    W,
                    20.0 / 9.0,
                    "#da121a",
                );
            }
            s
        }
        "ro" => v(&["#002b7f", "#fcd116", "#ce1126"]),
        "gr" => {
            let mut s = rect(0.0, 0.0, W, H, "#0d5eaf");
            for i in 0..4 {
                s += &rect(
                    0.0,
                    20.0 / 9.0 * (1 + 2 * i) as f32,
                    W,
                    20.0 / 9.0,
                    "#ffffff",
                );
            }
            s += &rect(0.0, 0.0, 11.1, 11.1, "#0d5eaf");
            s += &rect(4.45, 0.0, 2.2, 11.1, "#ffffff");
            s += &rect(0.0, 4.45, 11.1, 2.2, "#ffffff");
            s
        }
        "vn" => rect(0.0, 0.0, W, H, "#da251d") + &star(15.0, 10.5, 6.0, "#ffff00"),
        "th" => horizontal(&[
            ("#a51931", 1.0),
            ("#f4f5f8", 1.0),
            ("#2d2a4a", 2.0),
            ("#f4f5f8", 1.0),
            ("#a51931", 1.0),
        ]),
        "id" => h(&["#ce1126", "#ffffff"]),
        "bg" => h(&["#ffffff", "#00966e", "#d62612"]),
        "lv" => horizontal(&[("#9e3039", 2.0), ("#ffffff", 1.0), ("#9e3039", 2.0)]),
        "lt" => h(&["#fdb913", "#006a44", "#c1272d"]),
        "ee" => h(&["#0072ce", "#000000", "#ffffff"]),
        "al" => {
            rect(0.0, 0.0, W, H, "#e41e20")
                + &polygon("15,4 20,8 18,16 15,13 12,16 10,8", "#000000")
        }
        "hr" => {
            let mut s = h(&["#ff0000", "#ffffff", "#171796"]);
            s += &rect(12.5, 5.5, 5.0, 7.5, "#ffffff");
            for (x, y) in [(12.5, 5.5), (15.0, 8.0), (12.5, 10.5)] {
                s += &rect(x, y, 2.5, 2.5, "#ff0000");
            }
            s
        }
        "rs" => h(&["#c6363c", "#0c4076", "#ffffff"]) + &rect(7.0, 5.0, 4.5, 8.0, "#c6363c"),
        "ba" => rect(0.0, 0.0, W, H, "#002395") + &polygon("8,0 22,0 22,20", "#fecb00"),
        "si" => h(&["#ffffff", "#005da4", "#ed1c24"]) + &rect(7.0, 3.5, 5.0, 6.0, "#005da4"),
        "sk" => h(&["#ffffff", "#0b4ea2", "#ee1c25"]) + &rect(7.0, 4.5, 6.0, 9.0, "#ee1c25"),
        "mk" => {
            let mut s = rect(0.0, 0.0, W, H, "#d20000");
            s += r##"<path d="M0,0 L30,20 M30,0 L0,20 M15,0 L15,20 M0,10 L30,10" stroke="#ffe600" stroke-width="2.2"/>"##;
            s += &circle(15.0, 10.0, 3.6, "#d20000");
            s += &circle(15.0, 10.0, 2.8, "#ffe600");
            s
        }
        "ir" => h(&["#239f40", "#ffffff", "#da0000"]) + &circle(15.0, 10.0, 1.6, "#da0000"),
        "my" => {
            let mut s = rect(0.0, 0.0, W, H, "#ffffff");
            for i in 0..7 {
                s += &rect(0.0, 20.0 / 14.0 * (2 * i) as f32, W, 20.0 / 14.0, "#cc0001");
            }
            s += &rect(0.0, 0.0, 15.0, 11.4, "#010066");
            s += &circle(5.5, 5.7, 3.6, "#fc0");
            s += &circle(6.6, 5.7, 3.0, "#010066");
            s += &star(11.0, 5.7, 2.4, "#fc0");
            s
        }
        "ph" => {
            h(&["#0038a8", "#ce1126"])
                + &polygon("0,0 13,10 0,20", "#ffffff")
                + &circle(4.5, 10.0, 2.0, "#fcd116")
        }
        "bd" => rect(0.0, 0.0, W, H, "#006a4e") + &circle(13.5, 10.0, 5.6, "#f42a41"),
        "pk" => {
            rect(0.0, 0.0, W, H, "#01411c")
                + &rect(0.0, 0.0, 7.5, H, "#ffffff")
                + &circle(19.0, 10.0, 5.2, "#ffffff")
                + &circle(20.6, 8.8, 4.4, "#01411c")
                + &star(21.5, 8.5, 1.7, "#ffffff")
        }
        "gal" => {
            rect(0.0, 0.0, W, H, "#ffffff")
                + r##"<path d="M0,0 L30,20" stroke="#0099cc" stroke-width="5"/>"##
        }
        "eus" => {
            rect(0.0, 0.0, W, H, "#d52b1e")
                + r##"<path d="M0,0 L30,20 M30,0 L0,20" stroke="#009b48" stroke-width="3"/>"##
                + &rect(13.5, 0.0, 3.0, H, "#ffffff")
                + &rect(0.0, 8.5, W, 3.0, "#ffffff")
        }
        "ge" => {
            let mut s = rect(0.0, 0.0, W, H, "#ffffff");
            s += &rect(13.0, 0.0, 4.0, H, "#ff0000");
            s += &rect(0.0, 8.0, W, 4.0, "#ff0000");
            for (x, y) in [(6.5, 4.0), (23.5, 4.0), (6.5, 16.0), (23.5, 16.0)] {
                s += &rect(x - 1.6, y - 0.5, 3.2, 1.0, "#ff0000");
                s += &rect(x - 0.5, y - 1.6, 1.0, 3.2, "#ff0000");
            }
            s
        }
        "am" => h(&["#d90012", "#0033a0", "#f2a800"]),
        _ => return None,
    })
}

/// El SVG completo, con esquinas redondeadas y un borde muy suave (para que una bandera blanca
/// se distinga sobre un fondo claro).
fn svg(country: &str) -> Option<String> {
    let body = body(country)?;
    Some(format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="60" height="40" viewBox="0 0 30 20"><defs><clipPath id="c"><rect width="30" height="20" rx="2.5"/></clipPath></defs><g clip-path="url(#c)">{body}</g><rect x="0.25" y="0.25" width="29.5" height="19.5" rx="2.3" fill="none" stroke="#000" stroke-opacity="0.25" stroke-width="0.5"/></svg>"##
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_language_flag_is_drawn() {
        for key in crate::playback::language_keys() {
            if let Some(country) = country_of_language(key) {
                assert!(body(country).is_some(), "falta la bandera de {key}");
            }
        }
        assert!(body(country_of_language("Spanish (Latin America)").unwrap()).is_some());
    }

    /// Hoja con todas las banderas, para mirarlas:
    /// `RUSTREAM_FLAG_SHEET=hoja.svg cargo test -p rustream-app flag_sheet -- --ignored`.
    #[test]
    #[ignore]
    fn flag_sheet() {
        let path = std::env::var("RUSTREAM_FLAG_SHEET").expect("RUSTREAM_FLAG_SHEET");
        let mut out = String::from(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="720" height="320"><rect width="720" height="320" fill="#1a1625"/>"##,
        );
        for (i, country) in COUNTRIES.iter().enumerate() {
            let (x, y) = ((i % 10) as f32 * 70.0 + 10.0, (i / 10) as f32 * 50.0 + 10.0);
            out += &format!(
                r#"<g transform="translate({x},{y}) scale(1.6)">{}</g><text x="{}" y="{}" fill="white" font-size="10">{country}</text>"#,
                svg(country)
                    .unwrap()
                    .replace("width=\"60\" height=\"40\" ", ""),
                x + 52.0,
                y + 20.0
            );
        }
        out += "</svg>";
        std::fs::write(path, out).unwrap();
    }

    const COUNTRIES: [&str; 52] = [
        "gb", "es", "mx", "pt", "br", "fr", "de", "it", "jp", "kr", "cn", "ru", "sa", "nl", "pl",
        "tr", "se", "no", "dk", "fi", "is", "cz", "hu", "il", "in", "ua", "cat", "ro", "gr", "vn",
        "th", "id", "bg", "lv", "lt", "ee", "al", "hr", "rs", "ba", "si", "sk", "mk", "ir", "my",
        "ph", "bd", "pk", "gal", "eus", "ge", "am",
    ];

    #[test]
    fn flags_parse_as_svg() {
        for country in COUNTRIES {
            let svg = svg(country).unwrap();
            assert!(
                Image::load_from_svg_data(svg.as_bytes()).is_ok(),
                "SVG inválido: {country}"
            );
        }
    }
}
