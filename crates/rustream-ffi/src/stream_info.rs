//! Datos de una fuente a partir del texto libre que mandan los addons.
//!
//! No hay un formato estándar: cada addon arma `name` y `description` a su manera, con emojis
//! como etiquetas. Por ejemplo, Torrentio:
//!
//! ```text
//! name:        Torrentio\n1080p
//! description: Movie.2023.1080p.WEB-DL.x265\n👤 523 💾 2.1 GB ⚙️ ThePirateBay\n🇬🇧 / 🇪🇸
//! ```
//!
//! Es la misma idea que `streams.rs` del escritorio (que no se toca): se sacan la calidad, el
//! archivo, el tamaño, los seeders, el origen, los países de las banderas (que dan el idioma
//! del audio) y etiquetas técnicas (HDR, HEVC…). Los nombres de idioma los pone la app.

/// Lo que se pudo leer de una fuente.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StreamInfo {
    /// "4K", "1080p", "720p" o "SD"; vacío si no se sabe.
    pub quality: String,
    /// Nombre del archivo o primera línea útil de la descripción.
    pub file: String,
    pub size: Option<u64>,
    pub seeders: Option<u32>,
    /// Sitio o tracker de donde sale (Torrentio: "⚙️ ThePirateBay").
    pub origin: Option<String>,
    /// Códigos de país de las banderas ("GB", "ES"), sin repetir y en orden.
    pub flags: Vec<String>,
    /// HDR, Dolby Vision, HEVC, REMUX… y "MULTI"/"DUAL" si hay varios audios.
    pub tags: Vec<String>,
    /// Ya está en la caché de un servicio debrid: arranca enseguida.
    pub instant: bool,
}

/// Interpreta una fuente. `filename` y `video_size` vienen de los `behaviorHints`, si el addon
/// los manda.
pub fn parse(
    name: &str,
    description: &str,
    filename: Option<&str>,
    video_size: Option<u64>,
) -> StreamInfo {
    let all = format!("{name}\n{description}\n{}", filename.unwrap_or_default());
    let mut info = StreamInfo {
        quality: quality(&all).into(),
        seeders: number_after(&all, &['👤']),
        origin: text_after(&all, &['⚙', '🔎', '🌐']),
        flags: flags(&all),
        tags: tags(&all),
        instant: is_instant(name),
        ..Default::default()
    };
    info.size = size_after(&all).or(video_size.filter(|b| *b > 0));

    // Título: el archivo si se conoce; si no, la primera línea de la descripción que no sea
    // solo de etiquetas (👤, 💾…).
    let first_line = description
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !starts_with_marker(l) && !l.chars().any(is_marker));
    info.file = filename
        .or(first_line)
        .map(|t| t.replace(['\u{2063}', '\u{200b}'], ""))
        .unwrap_or_default();
    info
}

/// Calidad aproximada del texto.
fn quality(text: &str) -> &'static str {
    let text = text.to_lowercase();
    if text.contains("2160") || text.contains("4k") || text.contains("uhd") {
        "4K"
    } else if text.contains("1080") {
        "1080p"
    } else if text.contains("720") {
        "720p"
    } else if ["480", "576", "360", "dvd"]
        .iter()
        .any(|k| text.contains(k))
    {
        "SD"
    } else {
        ""
    }
}

fn starts_with_marker(line: &str) -> bool {
    line.chars()
        .next()
        .is_some_and(|c| is_marker(c) || is_flag_char(c))
}

/// Las marcas de Torrentio y parecidos: la línea que las lleva es de datos, no un nombre.
fn is_marker(c: char) -> bool {
    matches!(c, '👤' | '💾' | '⚙' | '🔎' | '🌐' | '📦')
}

/// El número que sigue a una de las marcas ("👤 523" → 523).
fn number_after(text: &str, marks: &[char]) -> Option<u32> {
    let start = text.find(|c| marks.contains(&c))?;
    let digits: String = text[start..]
        .chars()
        .skip(1)
        .skip_while(|c| !c.is_ascii_digit() && !c.is_alphabetic() && *c != '\n')
        .take_while(|c| c.is_ascii_digit())
        .collect();
    digits.parse().ok()
}

/// El texto que sigue a una de las marcas, hasta el fin de línea o el siguiente emoji.
fn text_after(text: &str, marks: &[char]) -> Option<String> {
    let start = text.find(|c| marks.contains(&c))?;
    let value: String = text[start..]
        .chars()
        .skip(1)
        .skip_while(|c| c.is_whitespace() || is_emoji_modifier(*c))
        .take_while(|c| *c != '\n' && !is_emoji(*c))
        .collect();
    let value = value.trim().to_string();
    (!value.is_empty()).then_some(value)
}

/// "💾 2.1 GB" o cualquier "número + GB/MB/TB" del texto, en bytes.
fn size_after(text: &str) -> Option<u64> {
    let words: Vec<&str> = text.split_whitespace().collect();
    // También pegado a la unidad ("2.1GB").
    let glued = words.iter().filter_map(|word| {
        let word = word.trim_matches(|c: char| !c.is_alphanumeric());
        let at = word
            .find(|c: char| c.is_alphabetic())
            .filter(|at| *at > 0)?;
        Some(word.split_at(at))
    });
    let spaced = words.windows(2).map(|pair| (pair[0], pair[1]));
    for (number, unit) in spaced.chain(glued) {
        let unit = unit.trim_matches(|c: char| !c.is_alphanumeric());
        let factor: f64 = match unit.to_ascii_uppercase().as_str() {
            "TB" | "TIB" => 1024f64.powi(4),
            "GB" | "GIB" => 1024f64.powi(3),
            "MB" | "MIB" => 1024f64.powi(2),
            _ => continue,
        };
        let number = number.trim_start_matches(|c: char| !c.is_ascii_digit());
        if let Ok(value) = number.replace(',', ".").parse::<f64>() {
            return Some((value * factor) as u64);
        }
    }
    None
}

fn is_flag_char(c: char) -> bool {
    ('\u{1F1E6}'..='\u{1F1FF}').contains(&c)
}

fn is_emoji(c: char) -> bool {
    let c = c as u32;
    (0x1F000..=0x1FFFF).contains(&c)
        || (0x2600..=0x27BF).contains(&c)
        || (0x2B00..=0x2BFF).contains(&c)
}

fn is_emoji_modifier(c: char) -> bool {
    matches!(c as u32, 0xFE00..=0xFE0F | 0x200D)
}

/// Países de las banderas del texto (🇪🇸 → "ES"), sin repetir. Si dice "latino" o "castellano" sin
/// la bandera se agrega ("MX", "ES"), y si no hay ninguna bandera pero sí varios audios, queda vacío
/// (las etiquetas MULTI/DUAL lo dicen).
fn flags(text: &str) -> Vec<String> {
    let mut found: Vec<String> = vec![];
    let chars: Vec<char> = text.chars().collect();
    let letter = |c: char| (b'A' + (c as u32 - 0x1F1E6) as u8) as char;
    let mut i = 0;
    while i + 1 < chars.len() {
        if is_flag_char(chars[i]) && is_flag_char(chars[i + 1]) {
            let country: String = [letter(chars[i]), letter(chars[i + 1])].iter().collect();
            if !found.contains(&country) {
                found.push(country);
            }
            i += 2;
        } else {
            i += 1;
        }
    }
    let lower = text.to_lowercase();
    let word = |w: &str| {
        lower
            .split(|c: char| !c.is_alphanumeric())
            .any(|part| part == w)
    };
    // "LAT" solo también puede ser letón: se toma con "Dual-Lat".
    let several = lower.contains("dual") || lower.contains("multi");
    let latin = lower.contains("latino") || word("latam") || (several && word("lat"));
    for (named, country) in [(latin, "MX"), (word("castellano"), "ES")] {
        if named && !found.iter().any(|c| c == country) {
            found.push(country.into());
        }
    }
    // Primero los que más se buscan (inglés, español y latino); el resto, como lo dio el addon.
    found.sort_by_key(|country| match country.as_str() {
        "GB" | "US" | "AU" | "CA" => 0,
        "ES" => 1,
        "MX" | "AR" | "CO" | "CL" | "PE" => 2,
        _ => 3,
    });
    found
}

/// Etiquetas técnicas que aparecen en el nombre del archivo o en la descripción.
fn tags(text: &str) -> Vec<String> {
    let lower = text.to_lowercase();
    let words: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric() && c != '+')
        .filter(|w| !w.is_empty())
        .map(str::to_ascii_lowercase)
        .collect();
    let has = |options: &[&str]| words.iter().any(|w| options.contains(&w.as_str()));
    let mut tags = vec![];
    if has(&["dv", "dovi", "dolbyvision"]) || lower.contains("dolby vision") {
        tags.push("Dolby Vision");
    }
    if has(&["hdr", "hdr10", "hdr10+"]) {
        tags.push("HDR");
    }
    if has(&["remux"]) {
        tags.push("REMUX");
    } else if has(&["bluray", "bdrip", "brrip"]) {
        tags.push("BluRay");
    } else if has(&["webdl", "webrip", "web"]) {
        tags.push("WEB");
    }
    if has(&["hevc", "x265", "h265"]) {
        tags.push("HEVC");
    } else if has(&["av1"]) {
        tags.push("AV1");
    } else if has(&["x264", "h264", "avc"]) {
        tags.push("H.264");
    }
    if has(&["atmos"]) {
        tags.push("Atmos");
    }
    // "TS" (telesync) no es lo mismo que la extensión de un archivo `.ts`.
    let ts = text
        .split_whitespace()
        .map(|w| w.strip_suffix(".ts").unwrap_or(w))
        .flat_map(|w| w.split(|c: char| !c.is_alphanumeric()))
        .any(|w| w.eq_ignore_ascii_case("ts"));
    if ts || has(&["cam", "camrip", "hdcam", "hdts", "telesync"]) {
        tags.push("CAM");
    }
    if lower.contains("multi audio") || lower.contains("multi-audio") {
        tags.push("MULTI");
    } else if lower.contains("dual audio") || lower.contains("dual-audio") || has(&["dual"]) {
        tags.push("DUAL");
    }
    tags.into_iter().map(str::to_string).collect()
}

/// "[RD+]", "[TB+]", "⚡": el servicio debrid ya tiene el archivo.
fn is_instant(name: &str) -> bool {
    name.contains('⚡')
        || name
            .split('[')
            .skip(1)
            .filter_map(|part| part.split(']').next())
            .any(|tag| tag.ends_with('+'))
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1024 * 1024 * 1024;

    #[test]
    fn parses_torrentio() {
        let i = parse(
            "Torrentio\n1080p",
            "The.Matrix.1999.1080p.BluRay.x265-RARBG\n👤 523 💾 2.1 GB ⚙️ ThePirateBay\nMulti Audio / 🇬🇧 / 🇪🇸 / 🇲🇽",
            None,
            None,
        );
        assert_eq!(i.quality, "1080p");
        assert_eq!(i.file, "The.Matrix.1999.1080p.BluRay.x265-RARBG");
        assert_eq!(i.seeders, Some(523));
        assert_eq!(i.size, Some((2.1 * GB as f64) as u64));
        assert_eq!(i.origin.as_deref(), Some("ThePirateBay"));
        assert_eq!(i.flags, ["GB", "ES", "MX"]);
        assert_eq!(i.tags, ["BluRay", "HEVC", "MULTI"]);
        assert!(!i.instant);
    }

    #[test]
    fn parses_debrid_and_hints() {
        let i = parse(
            "[RD+] Torrentio\n4k DV | HDR",
            "Movie 2160p\n💾 40 GB",
            Some("Movie.2160p.REMUX.mkv"),
            None,
        );
        assert!(i.instant);
        assert_eq!(i.quality, "4K");
        assert_eq!(i.file, "Movie.2160p.REMUX.mkv");
        assert_eq!(i.tags, ["Dolby Vision", "HDR", "REMUX"]);
        let i = parse("Addon", "", None, Some(734 * 1024 * 1024));
        assert_eq!(i.size, Some(734 * 1024 * 1024));
        assert_eq!(i.quality, "");
        assert_eq!(i.file, "");
    }

    #[test]
    fn latino_adds_a_flag_and_dual_is_tagged() {
        let i = parse("Addon", "Movie 720p Latino DUAL AAC", None, None);
        assert_eq!(i.flags, ["MX"]);
        assert_eq!(i.tags, ["DUAL"]);
        assert_eq!(i.quality, "720p");
    }

    #[test]
    fn reads_glued_sizes_and_spanish_names() {
        let i = parse("Addon", "Show.S01E02.Dual-Lat.1080p 2.1GB", None, None);
        assert_eq!(i.size, Some((2.1 * GB as f64) as u64));
        assert_eq!(i.flags, ["MX"]);
        let i = parse("Addon", "Show Castellano", Some("show.ts"), None);
        assert_eq!(i.flags, ["ES"]);
        assert_eq!(
            flags("🇫🇷 / 🇩🇪 / 🇲🇽 / 🇪🇸 / 🇮🇹 / 🇬🇧"),
            ["GB", "ES", "MX", "FR", "DE", "IT"]
        );
        assert!(i.tags.is_empty());
        assert_eq!(parse("Addon", "Movie TS 720p", None, None).tags, ["CAM"]);
    }
}
