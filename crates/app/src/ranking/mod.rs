//! Duels between two tracks, and the ranking of the tracks by the Elo
//! ratings the duels give (ADR 0001, `SetTrackField`). Read once on
//! request, and again after each duel, like the listening statistics.
//!
//! A duel's pair is picked to teach the ranking the most:
//! - the first track is one the ranking knows least (fewest duels);
//! - the second is one rated close to it: the outcome of a duel between
//!   tracks rated far apart is known in advance, so it teaches little;
//! - the tracks of the last few duels wait, so the same ones do not come
//!   back at once.
//!
//! The two tracks of a duel can be listened to before choosing
//! ([`preview`]), along their waveform: it tells where each gets loud or
//! quiet. A device with an importer decodes the two files for it once the
//! duel is shown, every time: a whole decode takes a fraction of a second,
//! and nothing is kept.

pub(crate) mod preview;

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;

use tape_catalog::{DuelCandidate, RatedTrack};
pub use tape_core::DuelOutcome;
use tape_core::{AlbumId, Elo, TrackId};

use crate::state::app::AppState;
use crate::{AppResult, Artwork, Position, duration_ms};

/// How many of the best-rated tracks the ranking shows.
pub const RANKING_ROWS: u32 = 100;
/// How many values a duel track's waveform has.
pub const WAVEFORM_BARS: usize = 64;
/// The tracks of this many last duels wait before dueling again.
const RECENT_TRACKS: usize = 12;
/// The rating gap at which an opponent is `1/e` times as likely as one
/// rated the same.
const RATING_SPREAD: f64 = 150.0;
/// What an opponent rated very far off still weighs, so that any pair can
/// come.
const FAR_OPPONENT: f64 = 0.02;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RankingViewModel {
    /// Whether it was read since the library opened.
    pub loaded: bool,
    /// The two tracks to decide between; `None` with fewer than two tracks.
    pub duel: Option<Duel>,
    /// The [`RANKING_ROWS`] best-rated tracks, best first.
    pub ranking: Vec<RankedTrackViewModel>,
    /// How many tracks have a rating.
    pub rated: u64,
    /// How many duels were decided.
    pub duels: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Duel {
    pub left: RankedTrackViewModel,
    pub right: RankedTrackViewModel,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RankedTrackViewModel {
    pub id: TrackId,
    pub title: String,
    /// All its artists, as the player shows them.
    pub artist: String,
    pub album_id: AlbumId,
    pub album: Option<String>,
    /// Its cover; only in a duel.
    pub artwork: Option<Artwork>,
    /// Its audio file is on this device: it can be played.
    pub local: bool,
    /// `None` until its first duel.
    pub rating: Option<u16>,
    pub duels: u32,
    pub duration_ms: u64,
    /// Where its preview is, moving while it plays; only in a duel.
    pub preview: Position,
    /// How loud it is along its length, [`WAVEFORM_BARS`] values, 255 for
    /// its loudest; only in a duel, once decoded.
    pub waveform: Option<Arc<[u8]>>,
}

/// A new duel, and the ranking.
pub(crate) async fn show(state: &AppState) -> AppResult<()> {
    preview::stop(state).await;
    let candidates = state.library.catalog.duel_candidates().await?;
    let pair = {
        let mut recent = state
            .recent_duels
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let pair = pick_duel(&candidates, &recent, rand::random::<f64>);
        if let Some((left, right)) = &pair {
            for id in [left, right] {
                if recent.len() == RECENT_TRACKS {
                    recent.pop_front();
                }
                recent.push_back(id.clone());
            }
        }
        pair
    };
    let (duel, files) = match pair {
        Some((left, right)) => duel(state, left, right).await?.unzip(),
        None => (None, None),
    };
    let ranking = state.library.catalog.ranking(RANKING_ROWS).await?;
    state.ranking.publish(RankingViewModel {
        loaded: true,
        duel,
        ranking: ranking
            .tracks
            .into_iter()
            .map(|track| ranked(track, None, false))
            .collect(),
        rated: ranking.rated,
        duels: ranking.duels,
    });
    if let (Some(files), Some(decoder)) = (files, state.decoder.get()) {
        for (track, path) in files {
            state.spawn_session_task(
                &tokio::runtime::Handle::current(),
                waveform(state.clone(), Arc::clone(decoder), track, path),
            );
        }
    }
    Ok(())
}

/// Decodes the file of a duel's track, and shows its waveform if the track
/// is still in the duel shown.
async fn waveform(
    state: AppState,
    decoder: Arc<dyn crate::files::importer::Importer>,
    track: TrackId,
    path: PathBuf,
) {
    let decoded = tokio::task::spawn_blocking(move || decoder.waveform(&path, WAVEFORM_BARS)).await;
    let waveform: Arc<[u8]> = match decoded {
        Ok(Ok(Some(waveform))) => waveform.into(),
        Ok(Ok(None)) => return,
        Ok(Err(error)) => return log::debug!("waveform: {error}"),
        Err(error) => return log::warn!("waveform: {error}"),
    };
    state.ranking.update(|view| {
        if let Some(duel) = &mut view.duel {
            for shown in [&mut duel.left, &mut duel.right] {
                if shown.id == track {
                    shown.waveform = Some(Arc::clone(&waveform));
                }
            }
        }
    });
}

/// The user decided the duel between `left` and `right`: rates them, then
/// shows a new duel. Nothing if that duel is no longer the one shown (a
/// second click on the same duel).
pub(crate) async fn decide(
    state: &AppState,
    left: TrackId,
    right: TrackId,
    outcome: DuelOutcome,
) -> AppResult<()> {
    let shown = state.ranking.read(|view| {
        view.duel
            .as_ref()
            .is_some_and(|duel| duel.left.id == left && duel.right.id == right)
    });
    if !shown {
        return Ok(());
    }
    state
        .library
        .catalog
        .decide_duel(&left, &right, outcome)
        .await?;
    show(state).await
}

/// The two tracks with their covers, and the audio files of those on this
/// device; `None` if one was deleted meanwhile.
async fn duel(
    state: &AppState,
    left: TrackId,
    right: TrackId,
) -> AppResult<Option<(Duel, Vec<(TrackId, PathBuf)>)>> {
    let library = &state.library;
    let mut tracks = library.catalog.rated_tracks(&[left, right]).await?;
    if tracks.len() != 2 {
        return Ok(None);
    }
    let files: Vec<tape_core::BlobId> = tracks
        .iter()
        .flat_map(|track| [track.cover_art, Some(track.blob_id)])
        .flatten()
        .collect();
    let local = library.local_files(&files).await?;
    let mut lookup = library.artwork_lookup();
    let files: Vec<(TrackId, PathBuf)> = tracks
        .iter()
        .filter_map(|track| Some((track.id.clone(), local.path(Some(&track.blob_id))?)))
        .collect();
    let right = tracks.pop().expect("two tracks");
    let left = tracks.pop().expect("two tracks");
    let [left, right] = [left, right].map(|track| {
        let artwork = lookup.get(track.cover_art.as_ref(), &local);
        let on_device = local.path(Some(&track.blob_id)).is_some();
        ranked(track, artwork, on_device)
    });
    Ok(Some((Duel { left, right }, files)))
}

fn ranked(track: RatedTrack, artwork: Option<Artwork>, local: bool) -> RankedTrackViewModel {
    RankedTrackViewModel {
        artist: track.artists.display(),
        id: track.id,
        title: track.title,
        album_id: track.album_id,
        album: track.album,
        artwork,
        local,
        rating: track.elo.map(|elo| elo.rating),
        duels: Elo::duels_of(track.elo),
        duration_ms: duration_ms(track.duration_seconds),
        preview: Position::default(),
        waveform: None,
    }
}

/// The pair of the next duel, in the order shown; `None` with fewer than two
/// tracks. `random` returns numbers in `[0, 1)`.
fn pick_duel(
    candidates: &[DuelCandidate],
    recent: &VecDeque<TrackId>,
    mut random: impl FnMut() -> f64,
) -> Option<(TrackId, TrackId)> {
    let fresh: Vec<&DuelCandidate> = candidates
        .iter()
        .filter(|candidate| !recent.contains(&candidate.id))
        .collect();
    let fresh = if fresh.len() >= 2 {
        fresh
    } else {
        candidates.iter().collect()
    };
    if fresh.len() < 2 {
        return None;
    }
    let anchor = weighted(&fresh, &mut random, |candidate| {
        1.0 / (1.0 + f64::from(Elo::duels_of(candidate.elo)))
    })?;
    let rating = f64::from(Elo::rating_of(anchor.elo));
    let opponents: Vec<&DuelCandidate> = fresh
        .iter()
        .copied()
        .filter(|candidate| candidate.id != anchor.id)
        .collect();
    let opponent = weighted(&opponents, &mut random, |candidate| {
        let gap = (f64::from(Elo::rating_of(candidate.elo)) - rating) / RATING_SPREAD;
        ((-gap * gap).exp() + FAR_OPPONENT) / (1.0 + f64::from(Elo::duels_of(candidate.elo))).sqrt()
    })?;
    let (left, right) = (anchor.id.clone(), opponent.id.clone());
    Some(if random() < 0.5 {
        (left, right)
    } else {
        (right, left)
    })
}

/// One of `items`, each as likely as its weight (all positive).
fn weighted<'a, T>(
    items: &[&'a T],
    random: &mut impl FnMut() -> f64,
    weight: impl Fn(&T) -> f64,
) -> Option<&'a T> {
    let weights: Vec<f64> = items.iter().map(|item| weight(item)).collect();
    let mut left = random() * weights.iter().sum::<f64>();
    for (item, weight) in items.iter().zip(weights) {
        if left < weight {
            return Some(item);
        }
        left -= weight;
    }
    // Rounding can leave a sliver past the last weight.
    items.last().copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(id: &str, rating: Option<u16>, duels: u32) -> DuelCandidate {
        DuelCandidate {
            id: TrackId(id.into()),
            elo: rating.map(|rating| Elo { rating, duels }),
        }
    }

    /// A deterministic sequence in `[0, 1)`.
    fn sequence(seed: u64) -> impl FnMut() -> f64 {
        let mut state = seed;
        move || {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (state >> 11) as f64 / (1u64 << 53) as f64
        }
    }

    fn counts(
        candidates: &[DuelCandidate],
        recent: &VecDeque<TrackId>,
    ) -> std::collections::HashMap<(String, String), usize> {
        let mut counts = std::collections::HashMap::new();
        let mut random = sequence(7);
        for _ in 0..4000 {
            let (left, right) = pick_duel(candidates, recent, &mut random).unwrap();
            let mut pair = [left.0, right.0];
            pair.sort();
            let [a, b] = pair;
            *counts.entry((a, b)).or_default() += 1;
        }
        counts
    }

    #[test]
    fn no_duel_without_two_tracks() {
        let one = [candidate("a", None, 0)];
        assert_eq!(pick_duel(&[], &VecDeque::new(), sequence(1)), None);
        assert_eq!(pick_duel(&one, &VecDeque::new(), sequence(1)), None);
    }

    #[test]
    fn a_track_never_duels_itself_and_two_tracks_always_duel() {
        let two = [candidate("a", None, 0), candidate("b", None, 0)];
        let recent: VecDeque<TrackId> = [TrackId("a".into())].into();
        let mut random = sequence(3);
        for _ in 0..100 {
            let (left, right) = pick_duel(&two, &recent, &mut random).unwrap();
            assert_ne!(left, right);
        }
    }

    #[test]
    fn close_ratings_duel_more_than_far_ones() {
        // 200 points between a and b, and between b and c; 400 between a
        // and c.
        let candidates = [
            candidate("a", Some(1500), 20),
            candidate("b", Some(1700), 20),
            candidate("c", Some(1900), 20),
        ];
        let counts = counts(&candidates, &VecDeque::new());
        let close = counts[&("a".into(), "b".into())];
        let far = counts.get(&("a".into(), "c".into())).copied().unwrap_or(0);
        assert!(close > 5 * far, "{counts:?}");
    }

    #[test]
    fn unrated_tracks_duel_more_than_settled_ones() {
        let candidates = [
            candidate("new", None, 0),
            candidate("old1", Some(1500), 60),
            candidate("old2", Some(1500), 60),
        ];
        let counts = counts(&candidates, &VecDeque::new());
        let settled = counts[&("old1".into(), "old2".into())];
        assert!(settled * 3 < 4000, "{counts:?}");
    }

    #[test]
    fn recent_tracks_wait() {
        let candidates = [
            candidate("a", None, 0),
            candidate("b", None, 0),
            candidate("c", None, 0),
            candidate("d", None, 0),
        ];
        let recent: VecDeque<TrackId> = [TrackId("a".into()), TrackId("b".into())].into();
        let counts = counts(&candidates, &recent);
        assert_eq!(
            counts.keys().collect::<Vec<_>>(),
            [&("c".into(), "d".into())]
        );
    }
}
