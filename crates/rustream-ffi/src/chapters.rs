//! Los capítulos de un archivo Matroska (`.mkv`), para "Saltar intro".
//!
//! Media3 no los da, así que se leen acá: se piden por HTTP (a la fuente directa o al servidor de
//! torrents local) solo los pedazos del archivo que hacen falta. No se consulta ningún servicio:
//! si el archivo no trae capítulos con nombre, no hay nada para saltar. El criterio de qué es una
//! intro es el del escritorio (`playback_extras.rs`).

use std::time::Duration;

use rustream_env::DesktopEnv;

/// Un capítulo más largo que esto no es una intro (hay películas con un capítulo "Opening" que
/// ya es parte de la historia).
const MAX_SKIP_MS: u64 = 240_000;
/// Cuánto se lee de una vez, y el tamaño más grande que se acepta para la lista de capítulos.
const CHUNK: u64 = 64 * 1024;
const MAX_CHAPTERS: u64 = 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(30);

// Identificadores de los elementos de Matroska.
const EBML: u32 = 0x1A45_DFA3;
const SEGMENT: u32 = 0x1853_8067;
const SEEK_HEAD: u32 = 0x114D_9B74;
const SEEK: u32 = 0x4DBB;
const SEEK_ID: u32 = 0x53AB;
const SEEK_POSITION: u32 = 0x53AC;
const CLUSTER: u32 = 0x1F43_B675;
const CHAPTERS: u32 = 0x1043_A770;
const EDITION: u32 = 0x45B9;
const EDITION_HIDDEN: u32 = 0x45BD;
const ATOM: u32 = 0xB6;
const ATOM_START: u32 = 0x91;
const ATOM_HIDDEN: u32 = 0x98;
const ATOM_DISPLAY: u32 = 0x80;
const ATOM_NAME: u32 = 0x85;

/// Qué es un tramo que se puede saltar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum SkipKind {
    Recap,
    Intro,
    Credits,
}

/// Un tramo que se puede saltar, en milisegundos.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct SkipRange {
    pub kind: SkipKind,
    pub start_ms: u64,
    pub end_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Chapter {
    start_ms: u64,
    title: String,
}

/// Los tramos para saltar del archivo en `url` (vacío si no tiene capítulos o no es Matroska).
pub(crate) async fn skips(url: &str) -> Result<Vec<SkipRange>, String> {
    Ok(ranges(&read_chapters(url).await?))
}

/// Si el nombre de un capítulo dice que es una intro, un resumen o los créditos.
fn skip_kind(title: &str) -> Option<SkipKind> {
    let lower = title.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let any = |list: &[&str]| words.iter().any(|w| list.contains(w));
    // "Opening credits" es la intro: se mira antes que los créditos.
    if any(&["recap", "previously", "anteriormente", "resumen"]) {
        Some(SkipKind::Recap)
    } else if any(&["intro", "opening", "op", "apertura"])
        || lower.contains("title sequence")
        || lower.contains("main title")
    {
        Some(SkipKind::Intro)
    } else if any(&["credits", "créditos", "creditos", "ending", "ed", "outro"]) {
        Some(SkipKind::Credits)
    } else {
        None
    }
}

/// Los créditos sin otro capítulo después no se saltan (para eso está el siguiente episodio).
fn ranges(chapters: &[Chapter]) -> Vec<SkipRange> {
    chapters
        .windows(2)
        .filter_map(|pair| {
            let (start_ms, end_ms) = (pair[0].start_ms, pair[1].start_ms);
            let kind = skip_kind(&pair[0].title)?;
            (end_ms > start_ms && end_ms - start_ms <= MAX_SKIP_MS).then_some(SkipRange {
                kind,
                start_ms,
                end_ms,
            })
        })
        .collect()
}

async fn read_chapters(url: &str) -> Result<Vec<Chapter>, String> {
    let head = fetch(url, 0, CHUNK).await?;
    let Some(at) = locate(&head) else {
        return Ok(vec![]);
    };
    let mut data = fetch(url, at, CHUNK).await?;
    let Some(element) = header(&data).filter(|e| e.id == CHAPTERS) else {
        return Ok(vec![]);
    };
    let size = element.size.filter(|s| *s <= MAX_CHAPTERS);
    let Some(total) = size.map(|s| element.header as u64 + s) else {
        return Ok(vec![]);
    };
    if (data.len() as u64) < total {
        data = fetch(url, at, total).await?;
    }
    let body = data
        .get(element.header..total as usize)
        .ok_or("the chapters are cut short")?;
    Ok(parse_chapters(body))
}

/// Un pedazo del archivo. Se corta al llegar a `length`, por si el servidor no entiende los
/// pedidos por partes y manda el archivo entero.
async fn fetch(url: &str, start: u64, length: u64) -> Result<Vec<u8>, String> {
    // Un torrent ya bajado se reproduce del disco.
    if let Some(path) = url::Url::parse(url)
        .ok()
        .filter(|u| u.scheme() == "file")
        .and_then(|u| u.to_file_path().ok())
    {
        return read_part(&path, start, length).map_err(|e| e.to_string());
    }
    let read = async {
        let mut response = DesktopEnv::http()
            .get(url)
            .header("Range", format!("bytes={start}-{}", start + length - 1))
            .send()
            .await
            .map_err(|e| e.to_string())?;
        let status = response.status().as_u16();
        if status != 206 && !(status == 200 && start == 0) {
            return Err(format!("HTTP {status}"));
        }
        let mut data = vec![];
        while let Some(part) = response.chunk().await.map_err(|e| e.to_string())? {
            data.extend_from_slice(&part);
            if data.len() as u64 >= length {
                data.truncate(length as usize);
                break;
            }
        }
        Ok(data)
    };
    tokio::time::timeout(TIMEOUT, read)
        .await
        .map_err(|_| "timed out".to_string())?
}

fn read_part(path: &std::path::Path, start: u64, length: u64) -> std::io::Result<Vec<u8>> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = std::fs::File::open(path)?;
    file.seek(SeekFrom::Start(start))?;
    let mut data = vec![];
    file.take(length).read_to_end(&mut data)?;
    Ok(data)
}

struct Element {
    id: u32,
    /// Cuánto ocupan el identificador y el tamaño.
    header: usize,
    /// `None` si no se sabe (un archivo transmitido en vivo).
    size: Option<u64>,
}

/// El elemento que empieza en `data`.
fn header(data: &[u8]) -> Option<Element> {
    let id_length = data.first()?.leading_zeros() as usize + 1;
    if id_length > 4 {
        return None;
    }
    let id = number(data.get(..id_length)?) as u32;
    let first = *data.get(id_length)?;
    let size_length = first.leading_zeros() as usize + 1;
    if size_length > 8 {
        return None;
    }
    let raw = number(data.get(id_length..id_length + size_length)?);
    let mask = (1u64 << (7 * size_length)) - 1;
    let size = raw & mask;
    Some(Element {
        id,
        header: id_length + size_length,
        size: (size != mask).then_some(size),
    })
}

fn number(bytes: &[u8]) -> u64 {
    bytes
        .iter()
        .take(8)
        .fold(0, |total, b| (total << 8) | u64::from(*b))
}

/// Los elementos de `data` que están enteros, con su contenido.
fn children(data: &[u8]) -> impl Iterator<Item = (u32, &[u8])> {
    let mut at = 0;
    std::iter::from_fn(move || {
        let element = header(data.get(at..)?)?;
        let start = at + element.header;
        let end = start.checked_add(usize::try_from(element.size?).ok()?)?;
        let body = data.get(start..end)?;
        at = end;
        Some((element.id, body))
    })
}

/// En qué byte del archivo empieza la lista de capítulos: lo dice el índice del principio o se la
/// encuentra antes del video.
fn locate(head: &[u8]) -> Option<u64> {
    let first = header(head).filter(|e| e.id == EBML)?;
    let segment_at = first.header + usize::try_from(first.size?).ok()?;
    let segment = header(head.get(segment_at..)?).filter(|e| e.id == SEGMENT)?;
    let body = segment_at + segment.header;
    let mut at = body;
    while let Some(element) = head.get(at..).and_then(header) {
        match element.id {
            CHAPTERS => return Some(at as u64),
            CLUSTER => return None,
            _ => {}
        }
        let start = at + element.header;
        let end = start.checked_add(usize::try_from(element.size?).ok()?)?;
        if element.id == SEEK_HEAD {
            if let Some(position) = seek_position(head.get(start..end)?) {
                return Some(body as u64 + position);
            }
        }
        at = end;
    }
    None
}

fn seek_position(seek_head: &[u8]) -> Option<u64> {
    children(seek_head)
        .filter(|(id, _)| *id == SEEK)
        .find_map(|(_, seek)| {
            let find = |wanted| children(seek).find(|(id, _)| *id == wanted).map(|c| c.1);
            (number(find(SEEK_ID)?) == u64::from(CHAPTERS))
                .then(|| find(SEEK_POSITION).map(number))
                .flatten()
        })
}

/// Los capítulos de la primera edición que no está oculta, en orden.
fn parse_chapters(body: &[u8]) -> Vec<Chapter> {
    let flag = |data: &[u8], wanted| children(data).any(|(id, v)| id == wanted && number(v) == 1);
    let Some((_, edition)) =
        children(body).find(|(id, e)| *id == EDITION && !flag(e, EDITION_HIDDEN))
    else {
        return vec![];
    };
    let mut chapters: Vec<Chapter> = children(edition)
        .filter(|(id, atom)| *id == ATOM && !flag(atom, ATOM_HIDDEN))
        .filter_map(|(_, atom)| {
            let start = children(atom).find(|(id, _)| *id == ATOM_START)?.1;
            let title = children(atom)
                .filter(|(id, _)| *id == ATOM_DISPLAY)
                .find_map(|(_, d)| children(d).find(|(id, _)| *id == ATOM_NAME))
                .map(|(_, name)| String::from_utf8_lossy(name).into_owned())
                .unwrap_or_default();
            Some(Chapter {
                // Vienen en nanosegundos.
                start_ms: number(start) / 1_000_000,
                title,
            })
        })
        .collect();
    chapters.sort_by_key(|c| c.start_ms);
    chapters
}

#[cfg(test)]
mod tests {
    use super::*;

    fn element(id: u32, body: &[u8]) -> Vec<u8> {
        let mut out: Vec<u8> = id
            .to_be_bytes()
            .into_iter()
            .skip_while(|b| *b == 0)
            .collect();
        // Tamaño siempre en 8 bytes.
        out.extend((body.len() as u64 | 1 << 56).to_be_bytes());
        out.extend(body);
        out
    }

    fn atom(start_ms: u64, title: &str) -> Vec<u8> {
        let mut body = element(ATOM_START, &(start_ms * 1_000_000).to_be_bytes());
        body.extend(element(ATOM_DISPLAY, &element(ATOM_NAME, title.as_bytes())));
        element(ATOM, &body)
    }

    fn chapter_list() -> Vec<u8> {
        let mut atoms = atom(0, "Recap");
        atoms.extend(atom(60_000, "Opening"));
        atoms.extend(atom(150_000, "Part 1"));
        atoms.extend(atom(1_300_000, "Ending"));
        element(CHAPTERS, &element(EDITION, &atoms))
    }

    #[test]
    fn finds_and_reads_the_chapters() {
        let ebml = element(EBML, b"x");
        let chapters = chapter_list();
        // Antes del video.
        let mut body = element(0x1549_A966, b"info");
        body.extend(&chapters);
        body.extend(element(CLUSTER, b"video"));
        let mut file = ebml.clone();
        file.extend(element(SEGMENT, &body));
        let at = locate(&file).unwrap() as usize;
        assert!(file[at..].starts_with(&chapters));

        // Después del video, con el índice que dice dónde.
        let mut seek = element(SEEK_ID, &CHAPTERS.to_be_bytes());
        seek.extend(element(SEEK_POSITION, &500u32.to_be_bytes()));
        let mut body = element(SEEK_HEAD, &element(SEEK, &seek));
        body.extend(element(CLUSTER, b"video"));
        let mut file = ebml.clone();
        file.extend(element(SEGMENT, &body));
        assert_eq!(locate(&file), Some(ebml.len() as u64 + 12 + 500));

        // Sin capítulos, o si no es Matroska.
        let mut file = ebml;
        file.extend(element(SEGMENT, &element(CLUSTER, b"video")));
        assert_eq!(locate(&file), None);
        assert_eq!(locate(b"\0\0\0\x20ftypisom"), None);
        assert_eq!(locate(&[]), None);

        let element = header(&chapters).unwrap();
        let list = parse_chapters(&chapters[element.header..]);
        assert_eq!(list.len(), 4);
        assert_eq!(
            ranges(&list),
            [
                SkipRange {
                    kind: SkipKind::Recap,
                    start_ms: 0,
                    end_ms: 60_000
                },
                SkipRange {
                    kind: SkipKind::Intro,
                    start_ms: 60_000,
                    end_ms: 150_000
                },
            ]
        );
    }

    #[test]
    fn knows_what_can_be_skipped() {
        assert_eq!(skip_kind("Intro"), Some(SkipKind::Intro));
        assert_eq!(skip_kind("Opening Credits"), Some(SkipKind::Intro));
        assert_eq!(skip_kind("End Credits"), Some(SkipKind::Credits));
        assert_eq!(skip_kind("Chapter 1"), None);
        // Un "Opening" largo ya es la película.
        let chapter = |start_ms, title: &str| Chapter {
            start_ms,
            title: title.into(),
        };
        assert!(ranges(&[chapter(0, "Opening"), chapter(300_000, "Two")]).is_empty());
    }

    /// Con un archivo de verdad: `CHAPTERS_URL=http://… cargo test -p rustream-ffi real_file -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn real_file() {
        let url = std::env::var("CHAPTERS_URL").unwrap();
        let dir = std::env::temp_dir().join("rustream-ffi-chapters");
        DesktopEnv::init(dir.clone(), dir.join("catalogs")).unwrap();
        println!("{:#?}", DesktopEnv::block_on(read_chapters(&url)));
    }
}
