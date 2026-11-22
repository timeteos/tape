//! Matching local album tracks against MusicBrainz release tracklists.
//!
//! Pure, deterministic matching: reuses `tape_catalog::normalize_words` for
//! Unicode/diacritic/punctuation folding, prefers exact punctuation matches
//! (so titles like `"Exchange"` and `"(Exchange)"` stay distinct), falls back
//! to affix-stripped titles and duration proximity, refuses to guess on
//! symmetric ties, and flags multiple equally good editions with different
//! assignments for user disambiguation.

use std::cmp::Reverse;
use std::collections::BTreeMap;

use tape_catalog::Track;
use tape_core::TrackId;
use tape_lookup::{ReleaseTrack, ReleaseTracklist};

use super::titles::number_affix;

/// A suggested position for one local track from a MusicBrainz release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackOrderAssignment {
    pub track_id: TrackId,
    /// `Some(disc)` for multi-disc releases (`disc_count > 1`); `None` for
    /// single-disc releases so single-disc albums keep their existing disc tags.
    pub disc_number: Option<u32>,
    pub track_number: u32,
    pub remote_title: String,
}

/// One MusicBrainz release matched against a local album's tracks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackOrderCandidate {
    pub release: ReleaseTracklist,
    pub assignments: Vec<TrackOrderAssignment>,
    pub unmatched_tracks: Vec<TrackId>,
    pub total_score: i64,
}

impl TrackOrderCandidate {
    pub fn assignment_for(&self, track_id: &TrackId) -> Option<&TrackOrderAssignment> {
        self.assignments
            .iter()
            .find(|assignment| &assignment.track_id == track_id)
    }

    fn effective_map(&self) -> BTreeMap<&TrackId, (Option<u32>, u32)> {
        self.assignments
            .iter()
            .map(|a| (&a.track_id, (a.disc_number, a.track_number)))
            .collect()
    }
}

/// Outcome of ranking one or more MusicBrainz release candidates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrackOrderResolution {
    /// No candidate matched any local track.
    NoMatch,
    /// A single best candidate (or tied candidates that produce the exact same
    /// track/disc numbers for every local track).
    Suggested(usize),
    /// Multiple top candidates tie in match quality while assigning different
    /// track or disc numbers: the user must pick an edition.
    Ambiguous(Vec<usize>),
}

/// Matches each local track to at most one track on `release`, and each track
/// on `release` to at most one local track.
pub fn match_release_tracklist(tracks: &[Track], release: ReleaseTracklist) -> TrackOrderCandidate {
    let local_forms: Vec<TitleForms> = tracks.iter().map(|t| TitleForms::new(&t.title)).collect();
    let remote_forms: Vec<TitleForms> = release
        .tracks
        .iter()
        .map(|t| TitleForms::new(&t.title))
        .collect();

    let mut edges: Vec<(i64, usize, usize)> = Vec::new();
    for (local_idx, local) in tracks.iter().enumerate() {
        for (remote_idx, remote) in release.tracks.iter().enumerate() {
            if let Some(score) = pair_score(
                &local_forms[local_idx],
                local.duration_seconds,
                &remote_forms[remote_idx],
                remote.duration_seconds,
            ) {
                edges.push((score, local_idx, remote_idx));
            }
        }
    }

    let mut used_local = vec![false; tracks.len()];
    let mut used_remote = vec![false; release.tracks.len()];
    let mut matched_pairs: Vec<(usize, usize, i64)> = Vec::new();

    while let Some(max_score) = edges
        .iter()
        .filter(|&&(_, l, r)| !used_local[l] && !used_remote[r])
        .map(|&(score, _, _)| score)
        .max()
    {
        let top: Vec<(usize, usize)> = edges
            .iter()
            .filter(|&&(score, l, r)| score == max_score && !used_local[l] && !used_remote[r])
            .map(|&(_, l, r)| (l, r))
            .collect();

        let mut local_deg: BTreeMap<usize, usize> = BTreeMap::new();
        let mut remote_deg: BTreeMap<usize, usize> = BTreeMap::new();
        for &(l, r) in &top {
            *local_deg.entry(l).or_default() += 1;
            *remote_deg.entry(r).or_default() += 1;
        }

        let unique: Vec<(usize, usize)> = top
            .iter()
            .copied()
            .filter(|&(l, r)| local_deg[&l] == 1 && remote_deg[&r] == 1)
            .collect();

        if !unique.is_empty() {
            for (l, r) in unique {
                used_local[l] = true;
                used_remote[r] = true;
                matched_pairs.push((l, r, max_score));
            }
        } else {
            // Every remaining edge at `max_score` is tied: do not guess which
            // track is which. Block the tied local tracks and contested remote
            // tracks so other unrelated tracks on the album can still match.
            for (l, r) in top {
                used_local[l] = true;
                if remote_deg[&r] > 1 {
                    used_remote[r] = true;
                }
            }
        }
    }

    matched_pairs.sort_by_key(|&(l, _, _)| l);
    let multi_disc = release.disc_count > 1;
    let mut total_score = 0i64;
    let mut assigned = vec![false; tracks.len()];
    let mut assignments = Vec::with_capacity(matched_pairs.len());
    for (local_idx, remote_idx, score) in matched_pairs {
        assigned[local_idx] = true;
        total_score += score;
        let remote: &ReleaseTrack = &release.tracks[remote_idx];
        assignments.push(TrackOrderAssignment {
            track_id: tracks[local_idx].id.clone(),
            disc_number: multi_disc.then_some(remote.disc_number),
            track_number: remote.track_number,
            remote_title: remote.title.clone(),
        });
    }
    let unmatched_tracks = tracks
        .iter()
        .enumerate()
        .filter(|(i, _)| !assigned[*i])
        .map(|(_, track)| track.id.clone())
        .collect();

    TrackOrderCandidate {
        release,
        assignments,
        unmatched_tracks,
        total_score,
    }
}

/// Matches every release candidate against `tracks`, ranks them best first,
/// and determines whether one edition can be pre-filled or user disambiguation
/// is required.
pub fn resolve_tracklist_candidates(
    tracks: &[Track],
    releases: Vec<ReleaseTracklist>,
) -> (Vec<TrackOrderCandidate>, TrackOrderResolution) {
    let mut candidates: Vec<TrackOrderCandidate> = releases
        .into_iter()
        .map(|release| match_release_tracklist(tracks, release))
        .collect();

    candidates.sort_by(|a, b| rank_key(a, tracks.len()).cmp(&rank_key(b, tracks.len())));

    if candidates.is_empty() || candidates[0].assignments.is_empty() {
        return (candidates, TrackOrderResolution::NoMatch);
    }

    let best = &candidates[0];
    let best_matched = best.assignments.len();
    let best_exact_count = best.release.tracks.len() == tracks.len();
    let best_map = best.effective_map();

    let mut ambiguous_indices = vec![0usize];
    let mut distinct_maps = vec![best_map];

    for (index, candidate) in candidates.iter().enumerate().skip(1) {
        if candidate.assignments.len() != best_matched {
            break;
        }
        let exact_count = candidate.release.tracks.len() == tracks.len();
        if exact_count != best_exact_count {
            break;
        }
        let map = candidate.effective_map();
        if !distinct_maps.contains(&map) {
            distinct_maps.push(map);
            ambiguous_indices.push(index);
        }
    }

    let resolution = if ambiguous_indices.len() > 1 {
        TrackOrderResolution::Ambiguous(ambiguous_indices)
    } else {
        TrackOrderResolution::Suggested(0)
    };

    (candidates, resolution)
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct RankKey<'a> {
    matched: Reverse<usize>,
    exact_count: Reverse<bool>,
    count_diff: usize,
    official: Reverse<bool>,
    total_score: Reverse<i64>,
    mb_score: Reverse<u8>,
    mbid: &'a str,
}

fn rank_key(c: &TrackOrderCandidate, local_count: usize) -> RankKey<'_> {
    RankKey {
        matched: Reverse(c.assignments.len()),
        exact_count: Reverse(c.release.tracks.len() == local_count),
        count_diff: c.release.tracks.len().abs_diff(local_count),
        official: Reverse(c.release.status.as_deref() == Some("Official")),
        total_score: Reverse(c.total_score),
        mb_score: Reverse(c.release.score),
        mbid: c.release.release_mbid.as_str(),
    }
}

struct TitleForms {
    trimmed_lower: String,
    words: Vec<String>,
    words_amp: Vec<String>,
    stripped_words: Vec<String>,
}

impl TitleForms {
    fn new(title: &str) -> Self {
        let trimmed_lower = title
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase();
        let words = tape_catalog::normalize_words(title);
        let words_amp = normalize_words_with_ampersand(title);
        let stripped = strip_title_affixes(title);
        let stripped_words = if stripped.is_empty() {
            Vec::new()
        } else {
            normalize_words_with_ampersand(&stripped)
        };
        Self {
            trimmed_lower,
            words,
            words_amp,
            stripped_words,
        }
    }
}

fn normalize_words_with_ampersand(text: &str) -> Vec<String> {
    if text.contains('&') {
        tape_catalog::normalize_words(&text.replace('&', " and "))
    } else {
        tape_catalog::normalize_words(text)
    }
}

/// Strips leading track numbers and trailing parenthetical/bracketed/dash
/// version or featuring suffixes, never emptying a title like `"(Exchange)"`.
fn strip_title_affixes(title: &str) -> String {
    let mut current = title.trim().to_owned();
    if let Some((cleaned, _)) = number_affix(&current, None) {
        current = cleaned;
    }
    loop {
        let trimmed = current.trim_end();
        let stripped = strip_trailing_group(trimmed, '(', ')')
            .or_else(|| strip_trailing_group(trimmed, '[', ']'))
            .or_else(|| strip_trailing_version_dash(trimmed));
        match stripped {
            Some(next) if next.chars().any(char::is_alphanumeric) => {
                current = next.trim().to_owned();
            }
            _ => break,
        }
    }
    current
}

fn strip_trailing_group(text: &str, open: char, close: char) -> Option<&str> {
    let without_close = text.strip_suffix(close)?;
    let start = without_close.rfind(open)?;
    let head = without_close[..start].trim_end();
    head.chars().any(char::is_alphanumeric).then_some(head)
}

fn strip_trailing_version_dash(text: &str) -> Option<&str> {
    for sep in [" - ", " – ", " — "] {
        if let Some((head, tail)) = text.rsplit_once(sep) {
            let head = head.trim_end();
            if head.chars().any(char::is_alphanumeric) && is_suffix_tag(tail) {
                return Some(head);
            }
        }
    }
    None
}

fn is_suffix_tag(tail: &str) -> bool {
    let words = tape_catalog::normalize_words(tail);
    words.iter().any(|word| {
        matches!(
            word.as_str(),
            "remaster"
                | "remastered"
                | "edit"
                | "mix"
                | "remix"
                | "version"
                | "take"
                | "demo"
                | "live"
                | "acoustic"
                | "instrumental"
                | "mono"
                | "stereo"
                | "bonus"
                | "deluxe"
                | "feat"
                | "ft"
                | "featuring"
                | "explicit"
                | "clean"
        )
    })
}

fn pair_score(
    local: &TitleForms,
    local_duration: Option<u32>,
    remote: &TitleForms,
    remote_duration: Option<u32>,
) -> Option<i64> {
    let base = if !local.trimmed_lower.is_empty() && local.trimmed_lower == remote.trimmed_lower {
        300
    } else if !local.words.is_empty() && local.words == remote.words {
        220
    } else if !local.words_amp.is_empty() && local.words_amp == remote.words_amp {
        200
    } else if !local.stripped_words.is_empty()
        && !remote.stripped_words.is_empty()
        && local.stripped_words == remote.stripped_words
    {
        140
    } else {
        return None;
    };

    let duration_delta = match (local_duration, remote_duration) {
        (Some(a), Some(b)) => {
            let diff = a.abs_diff(b);
            if diff <= 20 {
                25 - i64::from(diff)
            } else if diff <= 60 {
                0
            } else {
                -30
            }
        }
        _ => 0,
    };

    Some(base + duration_delta)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tape_core::{AlbumId, ArtistId, BlobId};

    fn local_track(id: &str, title: &str, duration_seconds: Option<u32>) -> Track {
        Track {
            id: TrackId(id.into()),
            blob_id: BlobId([0; 32]),
            size_bytes: 0,
            duration_seconds,
            title: title.into(),
            artist_id: ArtistId("artist-1".into()),
            artist: "Massive Attack".into(),
            album_id: AlbumId("album-1".into()),
            album: Some("Mezzanine".into()),
            album_artist: None,
            artist_sort_name: None,
            album_artist_sort_name: None,
            track_number: None,
            disc_number: None,
            year: Some(1998),
            cover_art: None,
            cover_art_size_bytes: None,
            listen_count: 0,
        }
    }

    fn remote_track(
        disc_number: u32,
        track_number: u32,
        title: &str,
        duration_seconds: Option<u32>,
    ) -> ReleaseTrack {
        ReleaseTrack {
            disc_number,
            track_number,
            title: title.into(),
            duration_seconds,
        }
    }

    fn release(
        mbid: &str,
        title: &str,
        disc_count: u32,
        tracks: Vec<ReleaseTrack>,
    ) -> ReleaseTracklist {
        ReleaseTracklist {
            release_mbid: mbid.into(),
            release_title: title.into(),
            artist_credit: "Massive Attack".into(),
            date: Some("1998-04-20".into()),
            country: Some("GB".into()),
            status: Some("Official".into()),
            disambiguation: String::new(),
            format: Some("CD".into()),
            disc_count,
            track_count: tracks.len() as u32,
            score: 100,
            tracks,
        }
    }

    #[test]
    fn matches_mezzanine_keeping_exchange_and_parenthesized_exchange_distinct() {
        let local = vec![
            local_track("t-a", "(Exchange)", Some(249)),
            local_track("t-b", "Angel", Some(379)),
            local_track("t-c", "Black Milk", Some(380)),
            local_track("t-d", "Dissolved Girl", Some(367)),
            local_track("t-e", "Exchange", Some(251)),
            local_track("t-f", "Group Four", Some(493)),
            local_track("t-g", "Inertia Creeps", Some(356)),
            local_track("t-h", "Man Next Door", Some(355)),
            local_track("t-i", "Mezzanine", Some(354)),
            local_track("t-j", "Risingson", Some(298)),
            local_track("t-k", "Teardrop", Some(329)),
        ];
        let mb = release(
            "11111111-1111-1111-1111-111111111111",
            "Mezzanine",
            1,
            vec![
                remote_track(1, 1, "Angel", Some(379)),
                remote_track(1, 2, "Risingson", Some(298)),
                remote_track(1, 3, "Teardrop", Some(329)),
                remote_track(1, 4, "Inertia Creeps", Some(356)),
                remote_track(1, 5, "Exchange", Some(251)),
                remote_track(1, 6, "Dissolved Girl", Some(367)),
                remote_track(1, 7, "Man Next Door", Some(355)),
                remote_track(1, 8, "Black Milk", Some(380)),
                remote_track(1, 9, "Mezzanine", Some(354)),
                remote_track(1, 10, "Group Four", Some(493)),
                remote_track(1, 11, "(Exchange)", Some(249)),
            ],
        );

        let candidate = match_release_tracklist(&local, mb);
        assert!(candidate.unmatched_tracks.is_empty());
        assert_eq!(candidate.assignments.len(), 11);
        assert_eq!(
            candidate
                .assignment_for(&TrackId("t-e".into()))
                .map(|a| (a.disc_number, a.track_number)),
            Some((None, 5))
        );
        assert_eq!(
            candidate
                .assignment_for(&TrackId("t-a".into()))
                .map(|a| (a.disc_number, a.track_number)),
            Some((None, 11))
        );
        assert_eq!(
            candidate
                .assignment_for(&TrackId("t-b".into()))
                .map(|a| (a.disc_number, a.track_number)),
            Some((None, 1))
        );
    }

    #[test]
    fn normalizes_diacritics_apostrophes_ampersand_and_affixes() {
        let local = vec![
            local_track("1", "L'Été", None),
            local_track("2", "Don't Panic", None),
            local_track("3", "Rock & Roll", None),
            local_track("4", "Teardrop (2019 Remaster)", None),
            local_track("5", "05 - Angel", None),
            local_track("6", "Black Milk - Single Edit", None),
        ];
        let mb = release(
            "11111111-1111-1111-1111-111111111111",
            "Album",
            1,
            vec![
                remote_track(1, 1, "L’ete", None),
                remote_track(1, 2, "Don’t Panic", None),
                remote_track(1, 3, "Rock and Roll", None),
                remote_track(1, 4, "Teardrop (feat. Elizabeth Fraser)", None),
                remote_track(1, 5, "Angel", None),
                remote_track(1, 6, "Black Milk", None),
            ],
        );

        let candidate = match_release_tracklist(&local, mb);
        assert!(candidate.unmatched_tracks.is_empty());
        for i in 1..=6u32 {
            assert_eq!(
                candidate
                    .assignment_for(&TrackId(i.to_string()))
                    .map(|a| a.track_number),
                Some(i)
            );
        }
    }

    #[test]
    fn handles_multi_disc_releases_and_sets_disc_numbers() {
        let local = vec![
            local_track("a", "Disc Two Opener", Some(200)),
            local_track("b", "Disc One Opener", Some(210)),
            local_track("c", "Disc Two Closer", Some(300)),
        ];
        let mb = release(
            "22222222-2222-2222-2222-222222222222",
            "Double Album",
            2,
            vec![
                remote_track(1, 1, "Disc One Opener", Some(210)),
                remote_track(1, 2, "Disc One Closer", Some(220)),
                remote_track(2, 1, "Disc Two Opener", Some(200)),
                remote_track(2, 2, "Disc Two Closer", Some(300)),
            ],
        );

        let candidate = match_release_tracklist(&local, mb);
        assert!(candidate.unmatched_tracks.is_empty());
        assert_eq!(
            candidate
                .assignment_for(&TrackId("b".into()))
                .map(|a| (a.disc_number, a.track_number)),
            Some((Some(1), 1))
        );
        assert_eq!(
            candidate
                .assignment_for(&TrackId("a".into()))
                .map(|a| (a.disc_number, a.track_number)),
            Some((Some(2), 1))
        );
        assert_eq!(
            candidate
                .assignment_for(&TrackId("c".into()))
                .map(|a| (a.disc_number, a.track_number)),
            Some((Some(2), 2))
        );
    }

    #[test]
    fn uses_duration_to_disambiguate_identical_titles_and_leaves_true_ties_unmatched() {
        let local_with_dur = vec![
            local_track("short", "Untitled", Some(30)),
            local_track("long", "Untitled", Some(240)),
        ];
        let mb_with_dur = release(
            "11111111-1111-1111-1111-111111111111",
            "Album",
            1,
            vec![
                remote_track(1, 1, "Untitled", Some(31)),
                remote_track(1, 8, "Untitled", Some(239)),
            ],
        );
        let matched = match_release_tracklist(&local_with_dur, mb_with_dur);
        assert!(matched.unmatched_tracks.is_empty());
        assert_eq!(
            matched
                .assignment_for(&TrackId("short".into()))
                .map(|a| a.track_number),
            Some(1)
        );
        assert_eq!(
            matched
                .assignment_for(&TrackId("long".into()))
                .map(|a| a.track_number),
            Some(8)
        );

        let local_tied = vec![
            local_track("u1", "Untitled", None),
            local_track("u2", "Untitled", None),
            local_track("ok", "Angel", None),
        ];
        let mb_tied = release(
            "11111111-1111-1111-1111-111111111111",
            "Album",
            1,
            vec![
                remote_track(1, 1, "Untitled", None),
                remote_track(1, 2, "Angel", None),
                remote_track(1, 3, "Untitled", None),
            ],
        );
        let tied = match_release_tracklist(&local_tied, mb_tied);
        assert_eq!(tied.assignments.len(), 1);
        assert_eq!(tied.assignments[0].track_id, TrackId("ok".into()));
        assert_eq!(tied.assignments[0].track_number, 2);
        assert_eq!(tied.unmatched_tracks.len(), 2);
    }

    #[test]
    fn flags_ambiguous_editions_when_top_candidates_disagree() {
        let local = vec![
            local_track("a", "Alpha", None),
            local_track("b", "Beta", None),
        ];
        let uk = release(
            "11111111-1111-1111-1111-111111111111",
            "Album",
            1,
            vec![
                remote_track(1, 1, "Alpha", None),
                remote_track(1, 2, "Beta", None),
            ],
        );
        let us = release(
            "22222222-2222-2222-2222-222222222222",
            "Album",
            1,
            vec![
                remote_track(1, 1, "Beta", None),
                remote_track(1, 2, "Alpha", None),
            ],
        );

        let (candidates, resolution) = resolve_tracklist_candidates(&local, vec![uk, us]);
        assert_eq!(candidates.len(), 2);
        assert_eq!(resolution, TrackOrderResolution::Ambiguous(vec![0, 1]));
    }

    #[test]
    fn does_not_flag_ambiguity_when_editions_produce_identical_numbers() {
        let local = vec![
            local_track("a", "Alpha", None),
            local_track("b", "Beta", None),
        ];
        let uk = release(
            "11111111-1111-1111-1111-111111111111",
            "Album",
            1,
            vec![
                remote_track(1, 1, "Alpha", None),
                remote_track(1, 2, "Beta", None),
            ],
        );
        let us = release(
            "22222222-2222-2222-2222-222222222222",
            "Album",
            1,
            vec![
                remote_track(1, 1, "Alpha", None),
                remote_track(1, 2, "Beta", None),
            ],
        );

        let (_, resolution) = resolve_tracklist_candidates(&local, vec![uk, us]);
        assert_eq!(resolution, TrackOrderResolution::Suggested(0));
    }

    #[test]
    fn prefers_deluxe_edition_matching_more_local_tracks_and_reports_no_match() {
        let local = vec![
            local_track("a", "Alpha", None),
            local_track("b", "Beta", None),
            local_track("c", "Bonus", None),
        ];
        let standard = release(
            "11111111-1111-1111-1111-111111111111",
            "Album",
            1,
            vec![
                remote_track(1, 1, "Alpha", None),
                remote_track(1, 2, "Beta", None),
            ],
        );
        let deluxe = release(
            "22222222-2222-2222-2222-222222222222",
            "Album (Deluxe)",
            1,
            vec![
                remote_track(1, 1, "Alpha", None),
                remote_track(1, 2, "Beta", None),
                remote_track(1, 3, "Bonus", None),
            ],
        );

        let (candidates, resolution) = resolve_tracklist_candidates(&local, vec![standard, deluxe]);
        assert_eq!(resolution, TrackOrderResolution::Suggested(0));
        assert_eq!(
            candidates[0].release.release_mbid,
            "22222222-2222-2222-2222-222222222222"
        );
        assert_eq!(candidates[0].assignments.len(), 3);

        let unrelated = release(
            "33333333-3333-3333-3333-333333333333",
            "Other",
            1,
            vec![remote_track(1, 1, "Unrelated Song", None)],
        );
        let (_, no_match) = resolve_tracklist_candidates(&local, vec![unrelated]);
        assert_eq!(no_match, TrackOrderResolution::NoMatch);
    }
}
