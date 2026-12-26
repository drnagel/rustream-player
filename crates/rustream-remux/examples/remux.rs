//! Pasa un MKV a una carpeta HLS, para revisarlo con ffprobe:
//! `cargo run -p rustream-remux --example remux -- video.mkv carpeta [pista de audio]`

use std::fs::{self, File};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let (input, out) = (&args[1], std::path::Path::new(&args[2]));
    let audio = args.get(3).map_or(Ok(0), |n| n.parse())?;
    let movie = rustream_remux::Movie::open(File::open(input)?)?;
    fs::create_dir_all(out)?;
    fs::write(
        out.join("master.m3u8"),
        movie.master_playlist(audio, "media.m3u8"),
    )?;
    let playlist = movie.media_playlist("init.mp4", |n| format!("{n}.m4s"));
    fs::write(out.join("media.m3u8"), playlist)?;
    fs::write(out.join("init.mp4"), movie.init(audio))?;
    for index in 0..movie.segment_count() {
        let data = movie.segment(File::open(input)?, audio, index)?;
        fs::write(out.join(format!("{index}.m4s")), data.unwrap_or_default())?;
    }
    println!(
        "{} segmentos, {:.1} s, {}, audio: {:?}",
        movie.segment_count(),
        movie.duration,
        movie.codecs(audio),
        movie
            .audio
            .iter()
            .map(|a| (a.codec, &a.language, a.channels))
            .collect::<Vec<_>>()
    );
    Ok(())
}
