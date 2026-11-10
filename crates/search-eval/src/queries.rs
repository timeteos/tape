//! Query generators: a table of (name, weight, generator). A generator turns a
//! target into what someone might type, or `None` when it does not apply to
//! that target (then the query is simply not counted). Adding a query type is
//! one line in [`TYPES`].

use crate::library::{ItemId, Library, is_absent};
use crate::rng::Rng;
use crate::text::{normalized, strip_accents, take_chars};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Section {
    Artist,
    Album,
    Track,
    /// Not a library item: a name that must find nothing.
    Absent,
}

impl Section {
    pub fn as_str(self) -> &'static str {
        match self {
            Section::Artist => "artist",
            Section::Album => "album",
            Section::Track => "track",
            Section::Absent => "absent",
        }
    }
}

/// An item to look for.
#[derive(Clone, Debug)]
pub struct Target {
    pub section: Section,
    pub id: ItemId,
    /// Title, album title or artist name.
    pub name: String,
    /// Track artist, album artist, or the artist itself.
    pub artist: String,
    /// Folded name: two items with the same key cannot be told apart by name.
    pub key: String,
}

impl Target {
    pub fn new(library: &Library, section: Section, id: ItemId) -> Target {
        let (name, artist) = match section {
            Section::Track => (
                library.tracks[id].title.clone(),
                library.tracks[id].artist.clone(),
            ),
            Section::Album => (
                library.albums[id].title.clone(),
                library.albums[id].artist.clone(),
            ),
            _ => (library.artists[id].clone(), library.artists[id].clone()),
        };
        let key = normalized(&name);
        Target {
            section,
            id,
            name,
            artist,
            key,
        }
    }
}

pub type Generator = fn(&Target, &mut Rng, &Library) -> Option<String>;

pub struct QueryType {
    pub name: &'static str,
    /// How bad a failure is: each query counts for its weight in the score.
    pub weight: u32,
    pub generate: Generator,
}

/// Weight of an `absent` query (success: nothing shown).
pub const ABSENT_WEIGHT: u32 = 5;
pub const ABSENT: &str = "absent";

macro_rules! q {
    ($name:literal, $weight:expr, $f:expr) => {
        QueryType {
            name: $name,
            weight: $weight,
            generate: $f,
        }
    };
}

pub const TYPES: &[QueryType] = &[
    q!("exact", 10, exact),
    q!("lowercase", 10, lowercase),
    q!("uppercase", 3, uppercase),
    q!("no_accents", 8, no_accents),
    q!("no_punctuation", 8, no_punctuation),
    q!("first_word", 5, first_word),
    q!("first_8", 6, |t, _, _| first_n(t, 8)),
    q!("first_5", 4, |t, _, _| first_n(t, 5)),
    q!("first_3", 2, |t, _, _| first_n(t, 3)),
    q!("later_word", 3, later_word),
    q!("two_words_reversed", 2, two_words_reversed),
    q!("track_and_artist", 8, track_and_artist),
    q!("artist_and_track", 6, artist_and_track),
    q!("album_and_artist", 6, album_and_artist),
    q!("typo_swap", 3, |t, r, _| typo_word(t, r, Typo::Swap)),
    q!("typo_missing", 3, |t, r, _| typo_word(t, r, Typo::Missing)),
    q!("typo_extra", 3, |t, r, _| typo_word(t, r, Typo::Extra)),
    q!("typo_keyboard", 3, |t, r, _| typo_word(
        t,
        r,
        Typo::Keyboard
    )),
    q!("first_5_with_typo", 2, first_5_with_typo),
    q!("typo_first_letter", 1, typo_first_letter),
    q!("two_typos", 1, two_typos),
    q!("inside_word", 1, inside_word),
];

fn exact(t: &Target, _: &mut Rng, _: &Library) -> Option<String> {
    Some(t.name.clone())
}

fn lowercase(t: &Target, _: &mut Rng, _: &Library) -> Option<String> {
    let q = t.name.to_lowercase();
    (q != t.name).then_some(q)
}

fn uppercase(t: &Target, _: &mut Rng, _: &Library) -> Option<String> {
    let q = t.name.to_uppercase();
    (q != t.name).then_some(q)
}

fn no_accents(t: &Target, _: &mut Rng, _: &Library) -> Option<String> {
    let q = strip_accents(&t.name);
    // Latin-ish names only: kana with voiced marks is not "accents".
    (q != t.name && q.chars().any(|c| c.is_ascii_alphabetic())).then_some(q)
}

fn is_punct(c: char) -> bool {
    !c.is_alphanumeric() && !c.is_whitespace()
}

fn no_punctuation(t: &Target, rng: &mut Rng, _: &Library) -> Option<String> {
    if !t.name.chars().any(is_punct) {
        return None;
    }
    // Typed either run together (`acdc`, `dont`) or spaced out (`2 2 5`).
    let joined = rng.below(2) == 0;
    let mut out = String::new();
    for c in t.name.chars() {
        if !is_punct(c) {
            out.push(c);
        } else if !joined || matches!(c, '-' | '–' | '—') {
            out.push(' ');
        }
    }
    let q = out.split_whitespace().collect::<Vec<_>>().join(" ");
    (!q.is_empty() && q != t.name).then_some(q)
}

/// Whitespace-separated words with punctuation trimmed off both ends.
fn plain_words(text: &str) -> Vec<String> {
    text.split_whitespace()
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()).to_owned())
        .filter(|w| !w.is_empty())
        .collect()
}

fn first_word(t: &Target, _: &mut Rng, _: &Library) -> Option<String> {
    let w = plain_words(&t.name);
    (w.len() >= 2).then(|| w[0].clone())
}

fn first_n(t: &Target, n: usize) -> Option<String> {
    if t.name.chars().count() <= n {
        return None;
    }
    let q = take_chars(&t.name, n).trim_end().to_owned();
    (!q.is_empty()).then_some(q)
}

fn later_word(t: &Target, rng: &mut Rng, _: &Library) -> Option<String> {
    let w = plain_words(&t.name);
    let later: Vec<&String> = w
        .iter()
        .skip(1)
        .filter(|x| x.chars().count() >= 4)
        .collect();
    rng.choose(&later).map(|s| (*s).clone())
}

fn two_words_reversed(t: &Target, _: &mut Rng, _: &Library) -> Option<String> {
    let w = plain_words(&t.name);
    (w.len() >= 2 && w[0] != w[1]).then(|| format!("{} {}", w[1], w[0]))
}

/// The word of an artist name that people say: the first that is not an article.
fn main_word(artist: &str) -> Option<String> {
    let w = plain_words(artist);
    w.iter()
        .find(|x| !matches!(x.to_lowercase().as_str(), "the" | "a" | "an" | "dj" | "mc"))
        .or(w.first())
        .cloned()
}

/// One or two leading words of a name.
fn lead_words(name: &str, rng: &mut Rng) -> Option<String> {
    let w = plain_words(name);
    if w.is_empty() {
        return None;
    }
    let n = if w.len() >= 2 { 1 + rng.below(2) } else { 1 };
    Some(w[..n].join(" "))
}

fn track_and_artist(t: &Target, rng: &mut Rng, _: &Library) -> Option<String> {
    if t.section != Section::Track {
        return None;
    }
    Some(format!(
        "{} {}",
        lead_words(&t.name, rng)?,
        main_word(&t.artist)?
    ))
}

fn artist_and_track(t: &Target, rng: &mut Rng, _: &Library) -> Option<String> {
    if t.section != Section::Track {
        return None;
    }
    Some(format!(
        "{} {}",
        main_word(&t.artist)?,
        lead_words(&t.name, rng)?
    ))
}

fn album_and_artist(t: &Target, rng: &mut Rng, _: &Library) -> Option<String> {
    if t.section != Section::Album {
        return None;
    }
    Some(format!(
        "{} {}",
        lead_words(&t.name, rng)?,
        main_word(&t.artist)?
    ))
}

#[derive(Clone, Copy, Debug)]
enum Typo {
    Swap,
    Missing,
    Extra,
    Keyboard,
}

const QWERTY: [&str; 3] = ["qwertyuiop", "asdfghjkl", "zxcvbnm"];

/// QWERTY neighbours of an ASCII letter: same row, the row above and below.
fn keyboard_neighbours(c: char) -> Vec<char> {
    let lower = c.to_ascii_lowercase();
    let mut out = Vec::new();
    for (r, row) in QWERTY.iter().enumerate() {
        let Some(col) = row.chars().position(|k| k == lower) else {
            continue;
        };
        let at = |r: isize, c: isize| -> Option<char> {
            let row = QWERTY.get(usize::try_from(r).ok()?)?;
            row.chars().nth(usize::try_from(c).ok()?)
        };
        let (r, col) = (r as isize, col as isize);
        for (dr, dc) in [(0, -1), (0, 1), (-1, 0), (-1, 1), (1, -1), (1, 0)] {
            if let Some(k) = at(r + dr, col + dc) {
                out.push(k);
            }
        }
    }
    out
}

fn same_case(like: char, c: char) -> char {
    if like.is_uppercase() {
        c.to_ascii_uppercase()
    } else {
        c
    }
}

/// Positions in `lo..hi` where an edit may happen: never the first letter of
/// a word, so the char before must be a letter too.
fn editable(chars: &[char], lo: usize, hi: usize, typo: Typo) -> Vec<usize> {
    (lo.max(1)..hi.min(chars.len()))
        .filter(|&i| chars[i].is_alphabetic() && chars[i - 1].is_alphabetic())
        .filter(|&i| match typo {
            Typo::Swap => {
                i + 1 < hi.min(chars.len())
                    && chars[i + 1].is_alphabetic()
                    && chars[i] != chars[i + 1]
            }
            Typo::Keyboard => !keyboard_neighbours(chars[i]).is_empty(),
            Typo::Missing | Typo::Extra => true,
        })
        .collect()
}

/// One edit at a random editable position in `lo..hi`.
fn edit(chars: &mut Vec<char>, lo: usize, hi: usize, typo: Typo, rng: &mut Rng) -> bool {
    let Some(&i) = rng.choose(&editable(chars, lo, hi, typo)) else {
        return false;
    };
    match typo {
        Typo::Swap => chars.swap(i, i + 1),
        Typo::Missing => {
            chars.remove(i);
        }
        Typo::Extra => chars.insert(i, chars[i]),
        Typo::Keyboard => {
            let n = keyboard_neighbours(chars[i]);
            let pick = n[rng.below(n.len())];
            chars[i] = same_case(chars[i], pick);
        }
    }
    true
}

/// Maximal runs of letters, as `(start, end)` char positions,
/// at least `min` long.
fn runs(chars: &[char], min: usize) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start = None;
    for i in 0..=chars.len() {
        let letter = chars.get(i).is_some_and(|c| c.is_alphabetic());
        match (letter, start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                if i - s >= min {
                    out.push((s, i));
                }
                start = None;
            }
            _ => {}
        }
    }
    out
}

fn typo_word(t: &Target, rng: &mut Rng, typo: Typo) -> Option<String> {
    let mut chars: Vec<char> = t.name.chars().collect();
    // Pick among the long words that can take this edit.
    let ok: Vec<(usize, usize)> = runs(&chars, 5)
        .into_iter()
        .filter(|&(s, e)| !editable(&chars, s, e, typo).is_empty())
        .collect();
    let &(s, e) = rng.choose(&ok)?;
    edit(&mut chars, s, e, typo, rng).then(|| chars.into_iter().collect())
}

fn first_5_with_typo(t: &Target, rng: &mut Rng, _: &Library) -> Option<String> {
    if t.name.chars().count() <= 5 {
        return None;
    }
    let mut chars: Vec<char> = take_chars(&t.name, 5).chars().collect();
    let all = [Typo::Swap, Typo::Missing, Typo::Extra, Typo::Keyboard];
    let possible: Vec<Typo> = all
        .into_iter()
        .filter(|ty| !editable(&chars, 0, 5, *ty).is_empty())
        .collect();
    let typo = *rng.choose(&possible)?;
    edit(&mut chars, 0, 5, typo, rng)
        .then(|| chars.into_iter().collect::<String>().trim_end().to_owned())
}

fn typo_first_letter(t: &Target, rng: &mut Rng, _: &Library) -> Option<String> {
    let mut chars: Vec<char> = t.name.chars().collect();
    let (s, _) = *runs(&chars, 4).first()?;
    let n = keyboard_neighbours(chars[s]);
    if n.is_empty() {
        return None;
    }
    let pick = n[rng.below(n.len())];
    chars[s] = same_case(chars[s], pick);
    Some(chars.into_iter().collect())
}

fn two_typos(t: &Target, rng: &mut Rng, _: &Library) -> Option<String> {
    let mut chars: Vec<char> = t.name.chars().collect();
    let long = runs(&chars, 8);
    let &(s, e) = rng.choose(&long)?;
    let mid = (s + e) / 2;
    let all = [Typo::Swap, Typo::Missing, Typo::Extra, Typo::Keyboard];
    // Right half first: it cannot shift the positions of the left half.
    let right: Vec<Typo> = all
        .into_iter()
        .filter(|ty| !editable(&chars, mid, e, *ty).is_empty())
        .collect();
    let left: Vec<Typo> = all
        .into_iter()
        .filter(|ty| !editable(&chars, s, mid - 1, *ty).is_empty())
        .collect();
    let (a, b) = (*rng.choose(&right)?, *rng.choose(&left)?);
    (edit(&mut chars, mid, e, a, rng) && edit(&mut chars, s, mid - 1, b, rng))
        .then(|| chars.into_iter().collect())
}

fn inside_word(t: &Target, rng: &mut Rng, _: &Library) -> Option<String> {
    let chars: Vec<char> = t.name.chars().collect();
    let &(s, e) = rng.choose(&runs(&chars, 6))?;
    let len = 3 + rng.below(3.min(e - s - 4));
    // Strictly inside: not at the start, and at least one letter after.
    let from = s + 1 + rng.below(e - s - len - 1);
    Some(chars[from..from + len].iter().collect::<String>())
}

/// One query of the plan.
#[derive(Clone, Debug)]
pub struct Planned {
    pub section: Section,
    pub target: Option<Target>,
    pub target_name: String,
    pub query_type: &'static str,
    pub weight: u32,
    pub text: String,
}

#[derive(Clone, Debug)]
pub struct Counts {
    pub tracks: usize,
    pub albums: usize,
    pub artists: usize,
    pub absent: usize,
}

/// The queries of one seed. Depends only on the seed, the counts, the library
/// and the absent names, never on the methods.
pub fn plan(
    library: &Library,
    seed: u64,
    counts: &Counts,
    absent: &[(String, String)],
) -> Vec<Planned> {
    let mut rng = Rng::derive(seed, &["targets"]);
    let mut targets = Vec::new();
    for (section, n, total) in [
        (Section::Track, counts.tracks, library.tracks.len()),
        (Section::Album, counts.albums, library.albums.len()),
        (Section::Artist, counts.artists, library.artists.len()),
    ] {
        for id in rng.sample(total, n) {
            targets.push(Target::new(library, section, id));
        }
    }
    let mut out = Vec::new();
    for target in targets {
        for ty in TYPES {
            let id = target.id.to_string();
            let mut rng = Rng::derive(seed, &[target.section.as_str(), &id, ty.name]);
            let Some(text) = (ty.generate)(&target, &mut rng, library) else {
                continue;
            };
            if text.trim().is_empty() {
                continue;
            }
            out.push(Planned {
                section: target.section,
                target_name: target.name.clone(),
                target: Some(target.clone()),
                query_type: ty.name,
                weight: ty.weight,
                text,
            });
        }
    }
    let pool: Vec<&(String, String)> = absent
        .iter()
        .filter(|(_, n)| is_absent(library, n))
        .collect();
    let mut rng = Rng::derive(seed, &["absent"]);
    for i in rng.sample(pool.len(), counts.absent) {
        let (_, name) = pool[i];
        out.push(Planned {
            section: Section::Absent,
            target: None,
            target_name: name.clone(),
            query_type: ABSENT,
            weight: ABSENT_WEIGHT,
            text: name.clone(),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(name: &str) -> Target {
        Target {
            section: Section::Track,
            id: 0,
            name: name.to_owned(),
            artist: "The Artist".to_owned(),
            key: normalized(name),
        }
    }

    const TRICKY: &[&str] = &[
        "Björk",
        "Mø",
        "宇多田ヒカル",
        "Привет мир",
        "!!!",
        "AC/DC",
        "A",
        "",
        "   ",
        "Don't Stop Believin'",
        "2:2:5",
        "Ünïcödé Spëcïal Tëst Wörds",
        "ÆØÅ ÆØÅ ÆØÅ",
        "ß",
        "x-ray spex",
        "😀😀😀😀😀😀😀😀😀",
        "e\u{301}e\u{301}e\u{301}e\u{301}e\u{301}e\u{301}e\u{301}e\u{301}e\u{301}",
    ];

    #[test]
    fn no_generator_panics_on_tricky_names() {
        let library = Library::default();
        for name in TRICKY {
            for seed in 0..20 {
                for ty in TYPES {
                    let mut rng = Rng::derive(seed, &[name, ty.name]);
                    if let Some(q) = (ty.generate)(&target(name), &mut rng, &library) {
                        // `exact` on an empty name is empty; `plan` drops blank queries.
                        assert!(
                            ty.name == "exact" || !q.trim().is_empty(),
                            "{} on {name:?}",
                            ty.name
                        );
                    }
                }
            }
        }
    }

    fn make(ty: &str, name: &str, seed: u64) -> Option<String> {
        let ty = TYPES.iter().find(|t| t.name == ty).unwrap();
        (ty.generate)(&target(name), &mut Rng::new(seed), &Library::default())
    }

    #[test]
    fn not_applicable_gives_none() {
        assert_eq!(make("first_word", "Radiohead", 1), None);
        assert_eq!(make("first_8", "Short", 1), None);
        assert_eq!(make("no_accents", "Radiohead", 1), None);
        assert_eq!(make("no_punctuation", "Radiohead", 1), None);
        assert_eq!(make("typo_swap", "Four Tet", 1), None);
        assert_eq!(make("two_typos", "Radio", 1), None);
        assert_eq!(make("inside_word", "Four Tet", 1), None);
        assert_eq!(make("uppercase", "ABC", 1), None);
        assert_eq!(make("lowercase", "abc", 1), None);
        assert_eq!(make("later_word", "Four Tet", 1), None);
        assert_eq!(make("exact", "", 1), Some(String::new()));
    }

    #[test]
    fn generators_do_what_they_say() {
        assert_eq!(make("no_accents", "Björk", 1).unwrap(), "Bjork");
        assert_eq!(make("no_accents", "Mø", 1).unwrap(), "Mo");
        assert_eq!(make("first_word", "Four Tet Remix", 1).unwrap(), "Four");
        assert_eq!(make("first_3", "Radiohead", 1).unwrap(), "Rad");
        assert_eq!(make("first_5", "Four Tet", 1).unwrap(), "Four");
        assert_eq!(make("later_word", "Four Tet Remix", 1).unwrap(), "Remix");
        assert_eq!(
            make("two_words_reversed", "Four Tet", 1).unwrap(),
            "Tet Four"
        );
        assert_eq!(
            make("track_and_artist", "Creep Now", 1).map(|q| q.ends_with("Artist")),
            Some(true)
        );
        assert!(matches!(
            make("no_punctuation", "AC/DC", 1).as_deref(),
            Some("ACDC" | "AC DC")
        ));
    }

    #[test]
    fn typos_keep_first_letter_and_change_one_edit() {
        for seed in 0..50 {
            for ty in ["typo_swap", "typo_missing", "typo_extra", "typo_keyboard"] {
                let q = make(ty, "Radiohead", seed).unwrap();
                assert!(q.starts_with('R'), "{ty}: {q}");
                assert_ne!(q, "Radiohead");
                assert!(q.chars().count().abs_diff(9) <= 1);
            }
            let q = make("inside_word", "Radiohead", seed).unwrap();
            assert!((3..=5).contains(&q.chars().count()) && "Radiohead"[1..].contains(&q));
            assert_ne!(make("two_typos", "Radiohead", seed).unwrap(), "Radiohead");
            assert_ne!(
                make("typo_first_letter", "Radiohead", seed)
                    .unwrap()
                    .chars()
                    .next(),
                Some('R')
            );
        }
    }

    #[test]
    fn keyboard_neighbours_are_close() {
        let n = keyboard_neighbours('s');
        for k in ['a', 'd', 'w', 'e', 'z', 'x'] {
            assert!(n.contains(&k), "{n:?}");
        }
        assert!(keyboard_neighbours('é').is_empty());
    }

    #[test]
    fn plan_is_stable_and_independent_of_other_seeds() {
        let tsv = "title\tartist\talbum\nCreep\tRadiohead\tPablo Honey\nTether\tCHVRCHES\tThe Bones of What You Believe\n\
                   Sunset Lover\tPetit Biscuit\tPresence\n";
        let library = Library::from_tsv("t", tsv).unwrap();
        let counts = Counts {
            tracks: 2,
            albums: 1,
            artists: 1,
            absent: 0,
        };
        let a = plan(&library, 3, &counts, &[]);
        let b = plan(&library, 3, &counts, &[]);
        let texts = |p: &[Planned]| p.iter().map(|q| q.text.clone()).collect::<Vec<_>>();
        assert_eq!(texts(&a), texts(&b));
        assert_ne!(texts(&a), texts(&plan(&library, 4, &counts, &[])));
        assert!(a.iter().filter(|q| q.section == Section::Track).count() >= 2);
    }

    #[test]
    fn absent_names_found_in_the_library_are_dropped() {
        let library = Library::from_tsv("t", "title\tartist\nCreep\tRadiohead\n").unwrap();
        let absent = vec![
            ("artist".to_owned(), "Oasis".to_owned()),
            ("artist".to_owned(), "radiohead".to_owned()),
        ];
        let counts = Counts {
            tracks: 0,
            albums: 0,
            artists: 0,
            absent: 10,
        };
        let planned = plan(&library, 1, &counts, &absent);
        assert_eq!(planned.len(), 1);
        assert_eq!(planned[0].text, "Oasis");
    }
}
