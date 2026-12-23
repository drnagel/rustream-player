//! Abrir un enlace pegado (en la búsqueda o en "Abrir enlace"): un magnet, un infoHash suelto o
//! la URL de un video. Así se puede ver un torrent sin un complemento.

use std::path::Path;

/// Extensiones de los videos que se ofrecen al elegir un archivo.
pub const VIDEO_EXTENSIONS: [&str; 14] = [
    "mkv", "mp4", "m4v", "webm", "mov", "avi", "ts", "m2ts", "mts", "wmv", "flv", "mpg", "mpeg",
    "ogv",
];
const TORRENT_EXTENSION: &str = "torrent";
const SUBTITLE_EXTENSIONS: [&str; 5] = ["srt", "ass", "ssa", "vtt", "sub"];

fn has_extension(path: &Path, extensions: &[&str]) -> bool {
    path.extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .is_some_and(|e| extensions.contains(&e.as_str()))
}

pub fn is_video(path: &Path) -> bool {
    has_extension(path, &VIDEO_EXTENSIONS)
}

pub fn is_torrent_file(path: &Path) -> bool {
    has_extension(path, &[TORRENT_EXTENSION])
}

/// Las extensiones que se ofrecen al elegir un archivo: videos y torrents.
pub fn file_extensions() -> Vec<&'static str> {
    let mut extensions = VIDEO_EXTENSIONS.to_vec();
    extensions.push(TORRENT_EXTENSION);
    extensions
}

pub fn is_subtitle(path: &Path) -> bool {
    has_extension(path, &SUBTITLE_EXTENSIONS)
}

/// Lo que se puede reproducir a partir del texto pegado.
#[derive(Debug, PartialEq)]
pub enum Link {
    /// Un torrent: infoHash en hexadecimal (minúsculas), trackers y nombre (`dn`), si vienen.
    Torrent {
        hash: String,
        trackers: Vec<String>,
        name: Option<String>,
    },
    /// Una URL que mpv abre directo (un archivo, un stream o una página que entiende yt-dlp).
    Url(String),
    /// Un archivo de esta computadora.
    File(std::path::PathBuf),
}

impl Link {
    /// La URL para mpv. Los torrents van por el servidor local (`{server}/` lo reemplaza
    /// `playback::play_url`); el archivo `-1` le pide al servidor el video más grande.
    pub fn play_url(&self) -> String {
        match self {
            Link::Torrent { hash, trackers, .. } => {
                let mut url = format!("{{server}}/{hash}/-1");
                for (i, tracker) in trackers.iter().enumerate() {
                    url.push(if i == 0 { '?' } else { '&' });
                    url.push_str("tr=");
                    url.extend(url::form_urlencoded::byte_serialize(tracker.as_bytes()));
                }
                url
            }
            Link::Url(url) => url.clone(),
            Link::File(path) => path.to_string_lossy().into_owned(),
        }
    }

    /// El nombre para mostrar en el reproductor.
    pub fn title(&self) -> String {
        match self {
            Link::Torrent {
                name: Some(name), ..
            } => name.clone(),
            Link::Torrent { hash, .. } => format!("Torrent {}", &hash[..8]),
            Link::File(path) => path
                .file_name()
                .map_or(String::new(), |name| name.to_string_lossy().into_owned()),
            Link::Url(url) => url
                .split(['?', '#'])
                .next()
                .and_then(|path| path.trim_end_matches('/').rsplit('/').next())
                .filter(|name| !name.is_empty())
                .map(|name| {
                    url::form_urlencoded::parse(name.as_bytes())
                        .map(|(k, v)| if v.is_empty() { k } else { v })
                        .next()
                        .map_or(name.to_string(), |n| n.into_owned())
                })
                .unwrap_or_else(|| url.clone()),
        }
    }
}

/// Interpreta el texto pegado. `None` si no es un enlace (entonces se busca como texto).
pub fn parse(text: &str) -> Option<Link> {
    let text = text.trim();
    if let Some(query) = strip_prefix_ci(text, "magnet:?") {
        return magnet(query);
    }
    if let Some(hash) = info_hash(text) {
        return Some(Link::Torrent {
            hash,
            trackers: vec![],
            name: None,
        });
    }
    let lower = text.to_ascii_lowercase();
    if (lower.starts_with("http://") || lower.starts_with("https://"))
        && !text.contains(char::is_whitespace)
    {
        return Some(Link::Url(text.to_string()));
    }
    // Una ruta completa ("Copiar como ruta" de Windows la deja entre comillas) o `file://`.
    let path = match url::Url::parse(text) {
        Ok(url) if url.scheme() == "file" => url.to_file_path().ok()?,
        _ => std::path::PathBuf::from(text.trim_matches(['"', '\''])),
    };
    (path.is_absolute() && path.is_file()).then_some(Link::File(path))
}

fn strip_prefix_ci<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    text.get(..prefix.len())
        .filter(|start| start.eq_ignore_ascii_case(prefix))
        .map(|_| &text[prefix.len()..])
}

fn magnet(query: &str) -> Option<Link> {
    let mut hash = None;
    let mut trackers = vec![];
    let mut name = None;
    for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
        match key.as_ref() {
            "xt" => {
                if let Some(id) = strip_prefix_ci(&value, "urn:btih:") {
                    hash = hash.or_else(|| info_hash(id));
                }
            }
            "tr" if value.contains("://") => trackers.push(value.into_owned()),
            "dn" if !value.trim().is_empty() => name = Some(value.trim().to_string()),
            _ => {}
        }
    }
    Some(Link::Torrent {
        hash: hash?,
        trackers,
        name,
    })
}

/// Un infoHash v1: 40 caracteres hexadecimales o 32 en base32. Devuelve el hexadecimal.
fn info_hash(text: &str) -> Option<String> {
    if text.len() == 40 && text.chars().all(|c| c.is_ascii_hexdigit()) {
        return Some(text.to_ascii_lowercase());
    }
    if text.len() == 32 {
        let bytes = base32(text)?;
        return Some(bytes.iter().map(|b| format!("{b:02x}")).collect());
    }
    None
}

/// Base32 de RFC 4648 (A-Z, 2-7), sin relleno: 32 caracteres → 20 bytes.
fn base32(text: &str) -> Option<Vec<u8>> {
    let mut bits: u64 = 0;
    let mut count = 0;
    let mut out = Vec::with_capacity(20);
    for c in text.chars() {
        let value = match c.to_ascii_uppercase() {
            c @ 'A'..='Z' => c as u64 - 'A' as u64,
            c @ '2'..='7' => c as u64 - '2' as u64 + 26,
            _ => return None,
        };
        bits = (bits << 5) | value;
        count += 5;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count) as u8);
            bits &= (1 << count) - 1;
        }
    }
    (out.len() == 20).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SINTEL: &str = "08ada5a7a6183aae1e09d831df6748d566095a10";

    #[test]
    fn parses_magnet() {
        let link = parse(&format!(
            "  magnet:?xt=urn:btih:{}&dn=Sintel&tr=udp%3A%2F%2Fexplodie.org%3A6969&tr=dht:x ",
            SINTEL.to_uppercase()
        ))
        .unwrap();
        assert_eq!(
            link,
            Link::Torrent {
                hash: SINTEL.into(),
                trackers: vec!["udp://explodie.org:6969".into()],
                name: Some("Sintel".into()),
            }
        );
        assert_eq!(
            link.play_url(),
            format!("{{server}}/{SINTEL}/-1?tr=udp%3A%2F%2Fexplodie.org%3A6969")
        );
        assert_eq!(link.title(), "Sintel");
    }

    #[test]
    fn parses_base32_and_bare_hash() {
        // El mismo infoHash de Sintel en base32.
        let link = parse("magnet:?xt=urn:btih:BCW2LJ5GDA5K4HQJ3AY56Z2I2VTASWQQ").unwrap();
        assert!(matches!(link, Link::Torrent { ref hash, .. } if hash == SINTEL));
        let link = parse(SINTEL).unwrap();
        assert_eq!(link.play_url(), format!("{{server}}/{SINTEL}/-1"));
        assert_eq!(link.title(), "Torrent 08ada5a7");
    }

    #[test]
    fn parses_local_files() {
        let path = std::env::temp_dir().join(format!("rustream link {}.mp4", std::process::id()));
        std::fs::write(&path, b"x").unwrap();
        let text = path.to_string_lossy().into_owned();
        let link = parse(&format!("\"{text}\"")).unwrap();
        assert_eq!(link.play_url(), text);
        assert!(link.title().starts_with("rustream link "));
        let url = url::Url::from_file_path(&path).unwrap();
        assert_eq!(parse(url.as_str()), Some(link));
        std::fs::remove_file(&path).unwrap();
        assert_eq!(parse(&text), None);
    }

    #[test]
    fn file_kinds() {
        assert!(is_video(Path::new("/tmp/Movie.MKV")) && !is_video(Path::new("/tmp/a.srt")));
        assert!(is_torrent_file(Path::new("/tmp/Sintel.Torrent")));
        assert!(!is_video(Path::new("a.torrent")) && file_extensions().contains(&"torrent"));
        assert!(is_subtitle(Path::new("a.SRT")) && !is_subtitle(Path::new("mkv")));
    }

    #[test]
    fn parses_urls_and_ignores_text() {
        let link = parse("https://example.com/videos/Sintel%20trailer.mp4?x=1").unwrap();
        assert_eq!(link.title(), "Sintel trailer.mp4");
        assert!(parse("the matrix").is_none());
        assert!(parse("magnet:?dn=sin-hash").is_none());
        assert!(parse("https://example.com/a b").is_none());
    }
}
