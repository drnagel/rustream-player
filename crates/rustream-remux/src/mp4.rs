//! Escritura del MP4 fragmentado.

use crate::{mkv::samples, Audio, AudioCodec, Frame, Movie, Video, VideoCodec, VIDEO_SCALE};

const VIDEO_ID: u32 = 1;
const AUDIO_ID: u32 = 2;

/// Una caja: tamaño, nombre y contenido.
fn boxed(name: &[u8; 4], parts: &[&[u8]]) -> Vec<u8> {
    let size = 8 + parts.iter().map(|p| p.len()).sum::<usize>();
    let mut out = Vec::with_capacity(size);
    out.extend((size as u32).to_be_bytes());
    out.extend(name);
    for part in parts {
        out.extend(*part);
    }
    out
}

/// Números de 32 bits, uno detrás del otro.
fn words(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_be_bytes()).collect()
}

fn halves(values: &[u16]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_be_bytes()).collect()
}

const MATRIX: [u32; 9] = [0x10000, 0, 0, 0, 0x10000, 0, 0, 0, 0x4000_0000];

pub(crate) fn video_codec_string(video: &Video) -> String {
    let c = &video.config;
    match video.codec {
        VideoCodec::H264 => format!("avc1.{:02X}{:02X}{:02X}", c[1], c[2], c[3]),
        VideoCodec::Hevc => {
            let space = ["", "A", "B", "C"][usize::from(c[1] >> 6)];
            let tier = if c[1] & 0x20 != 0 { 'H' } else { 'L' };
            let compatible = u32::from_be_bytes([c[2], c[3], c[4], c[5]]).reverse_bits();
            let mut out = format!("hvc1.{space}{}.{compatible:X}.{tier}{}", c[1] & 31, c[12]);
            let constraints = &c[6..12];
            let used = constraints
                .iter()
                .rposition(|b| *b != 0)
                .map_or(0, |i| i + 1);
            for byte in &constraints[..used] {
                out.push_str(&format!(".{byte:X}"));
            }
            out
        }
    }
}

pub(crate) fn init(movie: &Movie, audio: Option<&Audio>) -> Vec<u8> {
    let mut moov = vec![boxed(
        b"mvhd",
        &[
            &words(&[0, 0, 0, 1000, 0, 0x10000, 0x0100_0000, 0, 0]),
            &words(&MATRIX),
            &words(&[0, 0, 0, 0, 0, 0, AUDIO_ID + 1]),
        ],
    )];
    moov.push(video_track(&movie.video));
    let mut extends = trex(VIDEO_ID);
    if let Some(audio) = audio {
        moov.push(audio_track(audio));
        extends.extend(trex(AUDIO_ID));
    }
    moov.push(boxed(b"mvex", &[&extends]));
    let mut out = boxed(b"ftyp", &[b"iso6", &words(&[0]), b"iso6mp41cmfc"]);
    out.extend(boxed(b"moov", &[&moov.concat()]));
    out
}

fn trex(id: u32) -> Vec<u8> {
    boxed(b"trex", &[&words(&[0, id, 1, 0, 0, 0])])
}

/// La parte común de las dos pistas. `media` es `vmhd` o `smhd`, y `entry`, la descripción.
fn track(
    id: u32,
    size: (u32, u32),
    scale: u32,
    language: u16,
    handler: &[u8; 4],
    media: &[u8],
    entry: &[u8],
) -> Vec<u8> {
    let volume = if handler == b"soun" { 0x0100_0000 } else { 0 };
    let tkhd = boxed(
        b"tkhd",
        &[
            &words(&[7, 0, 0, id, 0, 0, 0, 0, 0, volume]),
            &words(&MATRIX),
            &words(&[size.0 << 16, size.1 << 16]),
        ],
    );
    let mdhd = boxed(
        b"mdhd",
        &[&words(&[0, 0, 0, scale, 0]), &halves(&[language, 0])],
    );
    let hdlr = boxed(
        b"hdlr",
        &[&words(&[0, 0]), handler, &words(&[0, 0, 0]), b"\0"],
    );
    let dref = boxed(
        b"dref",
        &[&words(&[0, 1]), &boxed(b"url ", &[&words(&[1])])],
    );
    let empty = |name| boxed(name, &[&words(&[0, 0])]);
    let stbl = boxed(
        b"stbl",
        &[
            &boxed(b"stsd", &[&words(&[0, 1]), entry]),
            &empty(b"stts"),
            &empty(b"stsc"),
            &boxed(b"stsz", &[&words(&[0, 0, 0])]),
            &empty(b"stco"),
        ],
    );
    let minf = boxed(b"minf", &[media, &boxed(b"dinf", &[&dref]), &stbl]);
    boxed(b"trak", &[&tkhd, &boxed(b"mdia", &[&mdhd, &hdlr, &minf])])
}

fn video_track(video: &Video) -> Vec<u8> {
    let (name, config) = match video.codec {
        VideoCodec::H264 => (b"avc1", b"avcC"),
        VideoCodec::Hevc => (b"hvc1", b"hvcC"),
    };
    let mut extra = boxed(config, &[&video.config]);
    if let Some(color) = video.color {
        let values = halves(&[color.primaries, color.transfer, color.matrix]);
        let range = [u8::from(color.full_range) << 7];
        extra.extend(boxed(b"colr", &[b"nclx", &values, &range]));
    }
    if video.display_width != video.width {
        extra.extend(boxed(
            b"pasp",
            &[&words(&[video.display_width, video.width])],
        ));
    }
    let entry = boxed(
        name,
        &[
            &words(&[0]),
            &halves(&[0, 1]),
            &words(&[0, 0, 0, 0]),
            &halves(&[video.width as u16, video.height as u16]),
            &words(&[0x48_0000, 0x48_0000, 0]),
            &halves(&[1]),
            &[0; 32],
            &halves(&[24, 0xffff]),
            &extra,
        ],
    );
    let vmhd = boxed(b"vmhd", &[&words(&[1, 0, 0])]);
    let size = (video.display_width, video.height);
    track(VIDEO_ID, size, VIDEO_SCALE, 0x55c4, b"vide", &vmhd, &entry)
}

fn audio_track(audio: &Audio) -> Vec<u8> {
    let (name, extra) = match audio.codec {
        AudioCodec::Aac => (b"mp4a", esds(&audio.config)),
        AudioCodec::Ac3 => (b"ac-3", boxed(b"dac3", &[&audio.config])),
        AudioCodec::Eac3 => (b"ec-3", boxed(b"dec3", &[&audio.config])),
    };
    let entry = boxed(
        name,
        &[
            &words(&[0]),
            &halves(&[0, 1]),
            &words(&[0, 0]),
            &halves(&[audio.channels, 16, 0, 0]),
            &words(&[audio.rate.min(0xffff) << 16]),
            &extra,
        ],
    );
    let smhd = boxed(b"smhd", &[&words(&[0, 0])]);
    let language = packed_language(&audio.language);
    track(
        AUDIO_ID,
        (0, 0),
        audio.rate,
        language,
        b"soun",
        &smhd,
        &entry,
    )
}

/// Tres letras de 5 bits; lo que no sea un código de tres letras va como "und".
fn packed_language(code: &str) -> u16 {
    let code = code.as_bytes();
    if code.len() != 3 || !code.iter().all(u8::is_ascii_lowercase) {
        return 0x55c4;
    }
    code.iter().fold(0, |n, b| (n << 5) | u16::from(b - 0x60))
}

fn esds(config: &[u8]) -> Vec<u8> {
    let tag = |id: u8, parts: &[&[u8]]| {
        let data = parts.concat();
        let mut out = vec![id, 0x80, 0x80, 0x80, data.len() as u8];
        out.extend(data);
        out
    };
    let decoder = tag(
        4,
        &[&[0x40, 0x15, 0, 0, 0], &words(&[0, 0]), &tag(5, &[config])],
    );
    let descriptor = tag(3, &[&[0, 0, 0], &decoder, &tag(6, &[&[2]])]);
    boxed(b"esds", &[&words(&[0]), &descriptor])
}

/// Un cuadro completo y uno que depende de otros (`sample_flags`).
const KEY: u32 = 0x0200_0000;
const DELTA: u32 = 0x0101_0000;

/// Un cuadro en el índice del segmento: duración, tamaño, banderas y demora hasta mostrarlo.
type Sample = [u32; 4];

fn video_samples(frames: &[Frame]) -> (i64, Vec<Sample>) {
    let shown: Vec<i64> = frames
        .iter()
        .map(|f| samples(f.time, VIDEO_SCALE))
        .collect();
    // El MKV guarda cuándo se muestra cada cuadro, y el MP4 también quiere cuándo se decodifica.
    // Son los mismos tiempos puestos en orden (la demora puede ser negativa).
    let mut decoded = shown.clone();
    decoded.sort_unstable();
    let count = decoded.len();
    let typical = if count > 1 {
        (decoded[count - 1] - decoded[0]) / (count as i64 - 1)
    } else {
        i64::from(VIDEO_SCALE / 24)
    };
    let out = (0..count).map(|i| {
        let next = decoded.get(i + 1).map_or(typical, |next| next - decoded[i]);
        [
            next as u32,
            frames[i].data.len() as u32,
            if frames[i].key { KEY } else { DELTA },
            (shown[i] - decoded[i]) as i32 as u32,
        ]
    });
    (decoded.first().copied().unwrap_or(0), out.collect())
}

fn audio_samples(audio: &Audio, frames: &[Frame]) -> (i64, Vec<Sample>) {
    let frame = i64::from(audio.frame);
    // El MKV redondea al milisegundo. Se vuelve al lugar exacto, contando cuadros desde el
    // principio; si no coincide (un hueco en el audio), vale lo que dice el archivo.
    let close = i64::from(audio.rate / 500);
    let times: Vec<i64> = frames
        .iter()
        .map(|f| {
            let time = samples(f.time, audio.rate);
            let count = (time - audio.start + frame / 2).div_euclid(frame);
            let exact = audio.start + count * frame;
            if (exact - time).abs() <= close {
                exact
            } else {
                time
            }
        })
        .collect();
    let out = (0..times.len()).map(|i| {
        let next = times.get(i + 1).map_or(frame, |next| next - times[i]);
        [next.max(1) as u32, frames[i].data.len() as u32, KEY, 0]
    });
    (times.first().copied().unwrap_or(0), out.collect())
}

fn traf(id: u32, start: i64, samples: &[Sample], offset: u32) -> Vec<u8> {
    // Posiciones desde el `moof`; duración, tamaño, banderas y demora por cuadro.
    let tfhd = boxed(b"tfhd", &[&words(&[0x02_0000, id])]);
    let tfdt = boxed(
        b"tfdt",
        &[&words(&[0x0100_0000]), &(start.max(0) as u64).to_be_bytes()],
    );
    let list: Vec<u8> = samples.iter().flat_map(|s| words(s)).collect();
    let trun = boxed(
        b"trun",
        &[&words(&[0x0100_0f01, samples.len() as u32, offset]), &list],
    );
    boxed(b"traf", &[&tfhd, &tfdt, &trun])
}

pub(crate) fn segment(
    sequence: u32,
    video: &[Frame],
    audio: Option<&Audio>,
    sound: &[Frame],
) -> Vec<u8> {
    let pictures = video_samples(video);
    let audio = audio
        .filter(|_| !sound.is_empty())
        .map(|audio| audio_samples(audio, sound));
    let size = |frames: &[Frame]| frames.iter().map(|f| f.data.len()).sum::<usize>();
    let build = |offset: u32| {
        let mut parts = boxed(b"mfhd", &[&words(&[0, sequence])]);
        if !video.is_empty() {
            parts.extend(traf(VIDEO_ID, pictures.0, &pictures.1, offset));
        }
        if let Some((start, samples)) = &audio {
            let offset = offset + size(video) as u32;
            parts.extend(traf(AUDIO_ID, *start, samples, offset));
        }
        boxed(b"moof", &[&parts])
    };
    // El tamaño del `moof` no depende de las posiciones: se arma una vez para saberlo.
    let moof = build(build(0).len() as u32 + 8);
    let data = size(video) + if audio.is_some() { size(sound) } else { 0 };
    let styp = boxed(b"styp", &[b"msdh", &words(&[0]), b"msdhmsix"]);
    let mut out = Vec::with_capacity(styp.len() + moof.len() + 8 + data);
    out.extend(styp);
    out.extend(moof);
    out.extend((data as u32 + 8).to_be_bytes());
    out.extend(b"mdat");
    let sound = if audio.is_some() { sound } else { &[] };
    for frame in video.iter().chain(sound) {
        out.extend(&frame.data);
    }
    out
}
