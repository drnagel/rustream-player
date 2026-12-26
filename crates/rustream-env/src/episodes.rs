//! Por qué episodio va una serie, y fuentes de otro episodio: algunos complementos, al pedir un episodio, mandan también otros de
//! la misma temporada.

/// Un episodio, para saber por dónde seguir.
#[derive(Clone, Copy, Debug)]
pub struct Seen<'a> {
    pub id: &'a str,
    pub season: u32,
    pub episode: u32,
    pub watched: bool,
    /// Ya salió.
    pub aired: bool,
}

/// El episodio para seguir una serie: el último que se abrió (`current`), si no se terminó; si ya
/// está visto, el primero sin ver después de lo último visto. `None` si no se empezó.
pub fn up_next<'a>(episodes: &[Seen<'a>], current: Option<&str>) -> Option<&'a str> {
    let opened = episodes.iter().find(|e| Some(e.id) == current);
    if let Some(opened) = opened.filter(|e| !e.watched) {
        return Some(opened.id);
    }
    // Los especiales (temporada 0) no cuentan.
    let mut regular: Vec<_> = episodes.iter().filter(|e| e.season > 0).collect();
    regular.sort_by_key(|e| (e.season, e.episode));
    let after = regular.iter().rposition(|e| e.watched).map(|at| at + 1);
    let pending = |from: usize| regular[from..].iter().find(|e| !e.watched && e.aired);
    let next = after.and_then(|at| pending(at).or_else(|| pending(0)));
    next.copied().or(opened).map(|e| e.id)
}

/// Los episodios que nombra un archivo ("S03E01", "s3 e1"): temporada, primero y último.
fn named(file: &str) -> Vec<(u32, u32, u32)> {
    let text: Vec<char> = file.to_lowercase().chars().collect();
    // Hasta `most` cifras desde `at`: el número y dónde termina.
    let number = |at: usize, most: usize| {
        let digits = text[at..].iter().take_while(|c| c.is_ascii_digit());
        let digits: String = digits.collect();
        let fits = !digits.is_empty() && digits.len() <= most;
        fits.then(|| Some((digits.parse::<u32>().ok()?, at + digits.len())))?
    };
    let gap = |at: usize| match text.get(at) {
        Some(' ' | '.' | '_' | '-') => at + 1,
        _ => at,
    };
    let mut found = vec![];
    for at in 0..text.len() {
        if text[at] != 's' || at > 0 && text[at - 1].is_alphanumeric() {
            continue;
        }
        let Some((season, end)) = number(at + 1, 2) else {
            continue;
        };
        let at = gap(end);
        if text.get(at) != Some(&'e') {
            continue;
        }
        let Some((first, mut end)) = number(at + 1, 4) else {
            continue;
        };
        // Varios en un archivo: "S01E01-E02", "S01E01E02".
        let mut last = first;
        while let Some(at) = Some(gap(end)).filter(|at| text.get(*at) == Some(&'e')) {
            let Some((next, after)) = number(at + 1, 4) else {
                break;
            };
            (last, end) = (last.max(next), after);
        }
        found.push((season, first, last));
    }
    found
}

/// Si el nombre de un archivo dice claramente que es de otro episodio, cuál ("S03E03"). Si no
/// nombra ninguno, o lo hace de otra forma ("- 25"), no se sabe y es `None`.
pub fn other_episode(file: &str, season: u32, episode: u32) -> Option<String> {
    let named = named(file);
    let same =
        |(s, first, last): &(u32, u32, u32)| *s == season && (*first..=*last).contains(&episode);
    let (s, first, _) = named.first().filter(|_| !named.iter().any(same))?;
    Some(format!("S{s:02}E{first:02}"))
}

#[cfg(test)]
mod tests {
    use super::{other_episode, up_next, Seen};

    #[test]
    fn continues_with_the_first_unwatched() {
        let ids = ["0:1", "1:1", "1:2", "2:1", "2:2", "2:3"];
        let next = |watched: &[&str], current| {
            let episodes = ids.map(|id| Seen {
                id,
                season: id[..1].parse().unwrap(),
                episode: id[2..].parse().unwrap(),
                watched: watched.contains(&id),
                aired: id != "2:3",
            });
            up_next(&episodes, current)
        };
        assert_eq!(next(&[], None), None);
        // A medio ver, o abierto sin ver.
        assert_eq!(next(&["1:1"], Some("1:2")), Some("1:2"));
        // Se volvió a abrir uno viejo ya visto.
        assert_eq!(next(&["1:1", "1:2"], Some("1:1")), Some("2:1"));
        assert_eq!(next(&["1:2"], None), Some("2:1"));
        // Al día: queda uno salteado, o nada.
        assert_eq!(next(&["1:1", "2:1", "2:2"], Some("2:2")), Some("1:2"));
        assert_eq!(
            next(&["1:1", "1:2", "2:1", "2:2"], Some("2:2")),
            Some("2:2")
        );
    }

    #[test]
    fn finds_other_episodes() {
        let other = |file| other_episode(file, 3, 1);
        assert_eq!(
            other("Ranma.1-2.2024.S03E03.Happosai.1080p.mkv").as_deref(),
            Some("S03E03")
        );
        assert_eq!(other("Show s1 e1.mkv").as_deref(), Some("S01E01"));
        assert_eq!(other("Show S03E10.mkv").as_deref(), Some("S03E10"));
        for same in [
            "Show.S03E01.mkv",
            "[Bloat] Show - S03E01v2 (WEB).mkv",
            "Show S03E01-E02.mkv",
            "Show.s3e1.mkv",
            // No se sabe.
            "[Erai-raws] Show 3rd Season - 01.mkv",
            "Show - 25.mkv",
            "Show S03 1080p.mkv",
            "Bones1e5.mkv",
            "",
        ] {
            assert_eq!(other(same), None, "{same}");
        }
        assert_eq!(other_episode("Show S03E01-E03.mkv", 3, 2), None);
    }
}
