//! The library under test, and the items the app's catalog derives from it.

use crate::rng::fnv1a;
use std::collections::HashMap;
use std::path::Path;

/// Index into `Library::tracks`, `::albums` or `::artists`, by section.
pub type ItemId = usize;

#[derive(Clone, Debug, Default)]
pub struct TrackRow {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub track: u32,
    pub disc: u32,
    pub year: u32,
}

/// An album as the catalog sees it: the title and the album artist (the
/// track artist when the album has none).
#[derive(Clone, Debug)]
pub struct AlbumRow {
    pub title: String,
    pub artist: String,
}

#[derive(Clone, Debug, Default)]
pub struct Library {
    pub name: String,
    /// Content hash of the source file, for the report.
    pub hash: String,
    pub tracks: Vec<TrackRow>,
    /// Distinct `(album, album artist or artist)`; tracks with no album give none.
    pub albums: Vec<AlbumRow>,
    /// Distinct, non-empty values of `artist` and `album_artist`, as credited.
    pub artists: Vec<String>,
}

impl Library {
    pub fn load(path: &Path) -> Result<Library, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let name = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "library".to_owned());
        let mut library = Library::from_tsv(&name, &text)?;
        library.hash = format!("fnv1a64:{:016x}", fnv1a(text.as_bytes()));
        Ok(library)
    }

    /// Header format (`title artist album album_artist track disc year`; the
    /// last three optional) or, with no header, four columns without numbers.
    pub fn from_tsv(name: &str, text: &str) -> Result<Library, String> {
        let mut lines = text.lines().filter(|l| !l.trim().is_empty()).peekable();
        let first: Vec<String> = match lines.peek() {
            Some(l) => l.split('\t').map(|s| s.trim().to_lowercase()).collect(),
            None => return Err("empty library".to_owned()),
        };
        let has_header =
            first.first().is_some_and(|f| f == "title") && first.iter().any(|f| f == "artist");
        let columns: Vec<String> = if has_header {
            lines.next();
            first
        } else {
            ["title", "artist", "album", "album_artist"]
                .map(str::to_owned)
                .to_vec()
        };
        let at = |key: &str| columns.iter().position(|c| c == key);
        let (c_title, c_artist, c_album, c_aa) =
            (at("title"), at("artist"), at("album"), at("album_artist"));
        let (c_track, c_disc, c_year) = (at("track"), at("disc"), at("year"));
        let mut tracks = Vec::new();
        for line in lines {
            let f: Vec<&str> = line.trim_end_matches('\r').split('\t').collect();
            let text = |c: Option<usize>| {
                c.and_then(|i| f.get(i))
                    .map_or(String::new(), |s| s.trim().to_owned())
            };
            let num = |c: Option<usize>| text(c).parse::<u32>().unwrap_or(0);
            tracks.push(TrackRow {
                title: text(c_title),
                artist: text(c_artist),
                album: text(c_album),
                album_artist: text(c_aa),
                track: num(c_track),
                disc: num(c_disc),
                year: num(c_year),
            });
        }
        Ok(Library::from_tracks(name, tracks))
    }

    pub fn from_tracks(name: &str, tracks: Vec<TrackRow>) -> Library {
        let mut albums: Vec<AlbumRow> = Vec::new();
        let mut album_seen: HashMap<(String, String), ()> = HashMap::new();
        let mut artists: Vec<String> = Vec::new();
        let mut artist_seen: HashMap<String, ()> = HashMap::new();
        for t in &tracks {
            for name in [&t.artist, &t.album_artist] {
                if !name.is_empty() && artist_seen.insert(name.clone(), ()).is_none() {
                    artists.push(name.clone());
                }
            }
            if !t.album.is_empty() {
                let artist = if t.album_artist.is_empty() {
                    &t.artist
                } else {
                    &t.album_artist
                };
                if album_seen
                    .insert((t.album.clone(), artist.clone()), ())
                    .is_none()
                {
                    albums.push(AlbumRow {
                        title: t.album.clone(),
                        artist: artist.clone(),
                    });
                }
            }
        }
        Library {
            name: name.to_owned(),
            hash: String::new(),
            tracks,
            albums,
            artists,
        }
    }

    /// The album artist of an album, or the track artist: who an album is by.
    pub fn album_credit(track: &TrackRow) -> &str {
        if track.album_artist.is_empty() {
            &track.artist
        } else {
            &track.album_artist
        }
    }
}

/// Names that must not be in the library, from `absent.tsv` (`kind name`).
pub fn load_absent(path: &Path) -> Result<Vec<(String, String)>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(parse_absent(&text))
}

pub fn parse_absent(text: &str) -> Vec<(String, String)> {
    text.lines()
        .map(|l| l.trim_end_matches('\r'))
        .filter_map(|l| l.split_once('\t'))
        .filter(|(k, n)| !(*k == "kind" && *n == "name") && !n.trim().is_empty())
        .map(|(k, n)| (k.trim().to_owned(), n.trim().to_owned()))
        .collect()
}

/// Whether a name is really absent: its normalized form equals no artist,
/// album or title of the library.
pub fn is_absent(library: &Library, name: &str) -> bool {
    let key = crate::text::normalized(name);
    if key.is_empty() {
        return false;
    }
    let same = |s: &str| crate::text::normalized(s) == key;
    !(library.artists.iter().any(|a| same(a))
        || library.albums.iter().any(|a| same(&a.title))
        || library.tracks.iter().any(|t| same(&t.title)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_format_with_optional_columns() {
        let l = Library::from_tsv(
            "t",
            "title\tartist\talbum\talbum_artist\ttrack\n\
            A\tX\tAlb\t\t3\nB\tX\t\t\t\nC\tY\tAlb\tVarious\t1\n",
        )
        .unwrap();
        assert_eq!(l.tracks.len(), 3);
        assert_eq!(l.tracks[0].track, 3);
        assert_eq!(l.tracks[0].disc, 0);
        assert_eq!(l.artists, ["X", "Y", "Various"]);
        // Two albums: (Alb, X) and (Alb, Various); the track with no album gives none.
        assert_eq!(l.albums.len(), 2);
    }

    #[test]
    fn headerless_four_columns() {
        let l = Library::from_tsv("t", "A\tX\tAlb\tZ\nB\tX\t\t\n").unwrap();
        assert_eq!(l.tracks[0].album_artist, "Z");
        assert_eq!(l.albums.len(), 1);
        assert_eq!(l.artists, ["X", "Z"]);
    }

    #[test]
    fn absent_file_and_check() {
        let l = Library::from_tsv("t", "title\tartist\nCreep\tRadiohead\n").unwrap();
        let names = parse_absent("kind\tname\nartist\tOasis\ntrack\tcreep\n");
        assert_eq!(names.len(), 2);
        assert!(is_absent(&l, "Oasis"));
        assert!(!is_absent(&l, "CREEP"));
        assert!(!is_absent(&l, "radiohead"));
    }
}
