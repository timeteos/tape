//! One album name spread over several album credits.
use super::text::{fold, name_key};
use super::{F, Finding, FindingKind, Fix, FixInput, Track, V, edit, tracks_text};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn check(tracks: &[Track], findings: &mut Vec<Finding>) {
    let mut album_names: BTreeMap<String, Vec<&Track>> = BTreeMap::new();
    for t in tracks {
        if let Some(album) = &t.album {
            album_names.entry(fold(album)).or_default().push(t);
        }
    }
    for (name, ts) in album_names {
        // Spellings of one credit are the similar-names check's.
        let credits: BTreeSet<_> = ts
            .iter()
            .map(|t| name_key(t.album_artist.as_deref().unwrap_or(&t.artist)))
            .collect();
        // A compilation without an album artist is split into one album per
        // artist; its tracks still fill distinct positions of one year. Two
        // albums that only share a name ("Greatest Hits") both have a track 1,
        // or different years; unnumbered tracks prove nothing.
        let mut positions = BTreeSet::new();
        let distinct_positions = ts.iter().all(|t| {
            t.track_number
                .is_some_and(|n| positions.insert((t.disc_number.unwrap_or(1), n)))
        });
        let years: BTreeSet<_> = ts.iter().filter_map(|t| t.year).collect();
        if credits.len() > 1 && distinct_positions && years.len() <= 1 {
            findings.push(Finding {
                key: format!("credits:{name}"),
                kind: FindingKind::SplitAlbum,
                tracks: ts.iter().map(|t| t.id.clone()).collect(),
                subject: ts[0].album.clone().unwrap_or_default(),
                reason: "Same album split across album credits; set one album artist if this \
                         is a compilation"
                    .into(),
                fix: Some(Fix {
                    action: format!("Set album artist for {}", tracks_text(ts.len())),
                    changes: Vec::new(),
                    input: Some(FixInput {
                        label: "Album artist".into(),
                        value: "Various Artists".into(),
                        hint: None,
                        suggestions: Vec::new(),
                        edits: ts
                            .iter()
                            .map(|t| {
                                let after = V::AlbumArtist("Various Artists".into());
                                edit(t, F::AlbumArtist, Some(after))
                            })
                            .collect(),
                    }),
                }),
                exact: false,
            });
        }
    }
}
