//! Un MKV mínimo armado a mano: grupos de bloques, cuadros agrupados, bytes comunes guardados
//! aparte, el índice al final y un cuadro completo en el medio de un cluster.

use std::io::{Cursor, Write};

use rustream_remux::{Error, Movie, Reason};

fn el(id: u32, data: &[u8]) -> Vec<u8> {
    let mut out: Vec<u8> = id
        .to_be_bytes()
        .into_iter()
        .skip_while(|b| *b == 0)
        .collect();
    out.extend((data.len() as u64 | 1 << 56).to_be_bytes());
    out.extend(data);
    out
}

fn num(id: u32, value: u64) -> Vec<u8> {
    el(id, &value.to_be_bytes())
}

/// Un bloque simple; `flags` lleva el cuadro completo (0x80) y la forma de agrupar.
fn block(track: u8, time: i16, flags: u8, data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x80 | track];
    out.extend(time.to_be_bytes());
    out.push(flags);
    out.extend(data);
    out
}

fn mkv(audio: &str, cues: bool) -> Vec<u8> {
    let video = [
        num(0xd7, 1),
        num(0x83, 1),
        el(0x86, b"V_MPEG4/ISO/AVC"),
        el(0x63a2, &[1, 100, 0, 31, 0xff, 0xe0, 0]),
        el(0xe0, &[num(0xb0, 1280), num(0xba, 720)].concat()),
        // Todos los cuadros empiezan con "V".
        el(
            0x6d80,
            &el(
                0x6240,
                &el(0x5034, &[num(0x4254, 3), el(0x4255, b"V")].concat()),
            ),
        ),
    ];
    let sound = [
        num(0xd7, 2),
        num(0x83, 2),
        el(0x86, audio.as_bytes()),
        el(0x63a2, &[0x11, 0x90]),
    ];
    // Subtítulos comprimidos con zlib, como los deja mkvmerge.
    let text = [
        num(0xd7, 3),
        num(0x83, 0x11),
        el(0x86, b"S_TEXT/UTF8"),
        el(0x22_b59c, b"spa"),
        el(0x6d80, &el(0x6240, &el(0x5034, &num(0x4254, 0)))),
    ];
    let subtitle = |time, words: &str| {
        let mut zlib = flate2::write::ZlibEncoder::new(vec![], Default::default());
        zlib.write_all(words.as_bytes()).unwrap();
        let data = block(3, time, 0, &zlib.finish().unwrap());
        el(0xa0, &[el(0xa1, &data), num(0x9b, 1500)].concat())
    };
    let tracks = el(
        0x1654_ae6b,
        &[
            el(0xae, &video.concat()),
            el(0xae, &sound.concat()),
            el(0xae, &text.concat()),
        ]
        .concat(),
    );
    let info = el(
        0x1549_a966,
        &[
            num(0x2a_d7b1, 1_000_000),
            el(0x4489, &10_000f64.to_be_bytes()),
        ]
        .concat(),
    );
    let group = |data: &[u8], key: bool| {
        let reference = if key { vec![] } else { num(0xfb, 1) };
        el(0xa0, &[el(0xa1, data), reference].concat())
    };
    let first = el(
        0x1f43_b675,
        &[
            num(0xe7, 0),
            el(0xa3, &block(1, 0, 0x80, b"k0")),
            // Tres cuadros de audio de 2, 3 y 1 bytes (formato EBML).
            el(0xa3, &block(2, 0, 0x86, b"\x02\x82\xc0aabbbc")),
            group(&block(1, 80, 0, b"p2"), false),
            group(&block(1, 40, 0, b"b1"), false),
            subtitle(60, "Hola"),
            // El segundo tramo empieza acá, sin cambiar de cluster.
            group(&block(1, 5000, 0, b"k3"), true),
            el(0xa3, &block(2, 5000, 0x80, b"dd")),
            subtitle(5200, "Chau"),
        ]
        .concat(),
    );
    let chapter = |seconds: u64, name: &str, hidden| {
        let name = el(0x80, &el(0x85, name.as_bytes()));
        let start = num(0x91, seconds * 1_000_000_000);
        el(0xb6, &[start, num(0x98, hidden), name].concat())
    };
    // Desordenados y con uno oculto, que no se cuenta.
    let edition = [
        chapter(5, "Part A", 0),
        chapter(1, "Opening", 0),
        chapter(3, "x", 1),
    ];
    let chapters = el(0x1043_a770, &el(0x45b9, &edition.concat()));
    let head = [info, tracks, chapters].concat();
    let index = |time, at: usize| {
        let place = el(0xb7, &[num(0xf7, 1), num(0xf1, at as u64)].concat());
        el(0xbb, &[num(0xb3, time), place].concat())
    };
    // El índice va al final; el SeekHead, que dice dónde, mide siempre lo mismo.
    let seek = |at: usize| {
        let entry = [
            el(0x53ab, &0x1c53_bb6bu32.to_be_bytes()),
            num(0x53ac, at as u64),
        ];
        el(0x114d_9b74, &el(0x4dbb, &entry.concat()))
    };
    let start = seek(0).len() + head.len();
    let mut body = [seek(start + first.len()), head, first].concat();
    if cues {
        body.extend(el(
            0x1c53_bb6b,
            &[index(0, start), index(5000, start)].concat(),
        ));
    }
    [el(0x1a45_dfa3, b""), el(0x1853_8067, &body)].concat()
}

/// Lo que va en el `mdat`: los datos de los cuadros, primero el video.
fn payload(segment: &[u8]) -> String {
    let at = segment.windows(4).position(|w| w == b"mdat").unwrap();
    String::from_utf8(segment[at + 4..].to_vec()).unwrap()
}

#[test]
fn splits_without_losing_frames() {
    let file = mkv("A_AAC", true);
    let movie = Movie::open(Cursor::new(&file)).unwrap();
    assert_eq!(movie.durations(), [5.0, 5.0]);
    let chapters = [(1.0, "Opening".to_string()), (5.0, "Part A".to_string())];
    assert_eq!(movie.chapters, chapters);
    assert_eq!(movie.codecs(0), "avc1.64001F,mp4a.40.2");
    let part = |n| movie.segment(Cursor::new(&file), 0, n).unwrap();
    assert_eq!(payload(&part(0).unwrap()), "Vk0Vp2Vb1aabbbc");
    assert_eq!(payload(&part(1).unwrap()), "Vk3dd");
    assert!(part(2).is_none());
}

#[test]
fn reads_the_subtitles_of_each_segment() {
    let file = mkv("A_AAC", true);
    let movie = Movie::open(Cursor::new(&file)).unwrap();
    assert_eq!(movie.subtitles[0].language, "spa");
    let lines = |n| {
        let found = movie.lines(Cursor::new(&file), 0, n).unwrap().unwrap();
        let line = |l: rustream_remux::Line| (l.start, l.end, l.text);
        found.into_iter().map(line).collect::<Vec<_>>()
    };
    assert_eq!(lines(0), [(60, Some(1560), "Hola".to_string())]);
    assert_eq!(lines(1), [(5200, Some(6700), "Chau".to_string())]);
    assert!(movie.lines(Cursor::new(&file), 1, 0).unwrap().is_none());
}

#[test]
fn says_what_the_browser_cannot_play() {
    let reason = |file: &[u8]| match Movie::open(Cursor::new(file)) {
        Err(Error::Unsupported(reason)) => reason,
        other => panic!("{other:?}"),
    };
    let audio = Reason::Audio(vec!["A_DTS".into()]);
    assert_eq!(reason(&mkv("A_DTS", true)), audio);
    assert_eq!(reason(&mkv("A_AAC", false)), Reason::NoIndex);
    assert_eq!(reason(b"\0\0\0\x18ftypisom"), Reason::Container);
}

/// Un archivo cortado o dañado da un error, pero nunca hace caer el programa.
#[test]
fn damaged_files_do_not_panic() {
    let file = mkv("A_AAC", true);
    for at in 0..file.len() {
        for value in [0, 0x7f, 0xff] {
            let mut bad = file.clone();
            bad[at] = value;
            for bad in [&bad[..], &file[..at]] {
                if let Ok(movie) = Movie::open(Cursor::new(bad)) {
                    movie.init(0);
                    movie.media_playlist("i", |n| n.to_string());
                    for n in 0..movie.segment_count().min(4) {
                        let _ = movie.segment(Cursor::new(bad), 0, n);
                        let _ = movie.lines(Cursor::new(bad), 0, n);
                    }
                }
            }
        }
    }
}
