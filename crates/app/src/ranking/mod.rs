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
//! quiet. A device with an importer decodes the shown pair first, then
//! prefetches waveforms for the next couple of upcoming duels into a small
//! session cache keyed by immutable `BlobId`.

pub(crate) mod preview;

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use tape_catalog::{DuelCandidate, RatedTrack, artist_links};
pub use tape_core::DuelOutcome;
use tape_core::{AlbumId, ArtistLink, BlobId, Elo, TrackId};

use crate::state::app::AppState;
use crate::{AppResult, Artwork, Position, duration_ms};

/// How many of the best-rated tracks the ranking shows.
pub const RANKING_ROWS: u32 = 100;
/// How many values a duel track's waveform has.
pub const WAVEFORM_BARS: usize = 64;
/// The tracks of this many last duels wait before dueling again.
const RECENT_TRACKS: usize = 12;
/// How many upcoming duels to prefetch ahead of the one shown.
const PREFETCH_DUELS: usize = 2;
/// Bounded cache of decoded waveforms keyed by `BlobId` (~64 B each).
const WAVEFORM_CACHE_MAX: usize = 64;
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
    /// Its artist pages, for context-menu navigation.
    pub artists: Vec<ArtistLink>,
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

/// Session state for duels: recent tracks, upcoming prefetched pairs, and a
/// small cache of decoded waveforms keyed by immutable `BlobId`.
pub(crate) struct DuelState {
    inner: Mutex<DuelInner>,
    /// Bounds concurrent waveform decodes so background prefetching never
    /// crowds out playback or the UI.
    permits: Arc<tokio::sync::Semaphore>,
}

impl Default for DuelState {
    fn default() -> Self {
        Self {
            inner: Mutex::default(),
            permits: Arc::new(tokio::sync::Semaphore::new(2)),
        }
    }
}

#[derive(Default)]
struct DuelInner {
    recent: VecDeque<TrackId>,
    upcoming: VecDeque<(TrackId, TrackId)>,
    shown_blobs: Option<[(TrackId, BlobId); 2]>,
    waveforms: HashMap<BlobId, Arc<[u8]>>,
    waveform_order: VecDeque<BlobId>,
    in_flight: HashSet<BlobId>,
}

impl DuelState {
    fn lock(&self) -> std::sync::MutexGuard<'_, DuelInner> {
        self.inner.lock().unwrap_or_else(|error| error.into_inner())
    }
}

/// A new duel, and the ranking.
pub(crate) async fn show(state: &AppState) -> AppResult<()> {
    preview::stop(state).await;
    let candidates = state.library.catalog.duel_candidates().await?;
    let pair = {
        let valid: HashSet<&TrackId> = candidates.iter().map(|c| &c.id).collect();
        let mut inner = state.duels.lock();
        let mut pair = None;
        while let Some((left, right)) = inner.upcoming.pop_front() {
            if valid.contains(&left) && valid.contains(&right) {
                pair = Some((left, right));
                break;
            }
        }
        let pair = pair.or_else(|| pick_duel(&candidates, &inner.recent, rand::random::<f64>));
        if let Some((left, right)) = &pair {
            for id in [left, right] {
                if inner.recent.len() == RECENT_TRACKS {
                    inner.recent.pop_front();
                }
                inner.recent.push_back(id.clone());
            }
        }
        pair
    };
    let duel_fut = async {
        match pair {
            Some((left, right)) => duel(state, left, right).await,
            None => Ok(None),
        }
    };
    let ranking_fut = async { Ok(state.library.catalog.ranking(RANKING_ROWS).await?) };
    let (loaded, ranking) = tokio::try_join!(duel_fut, ranking_fut)?;
    let (mut shown_duel, shown_blobs, shown_files) = match loaded {
        Some(loaded) => (Some(loaded.duel), Some(loaded.blobs), loaded.files),
        None => (None, None, Vec::new()),
    };
    // Attach cached waveforms, publish the view, and choose upcoming pairs
    // under the same lock as waveform completion so no completed waveform can
    // be missed between cache lookup and publish.
    let (missing_shown, upcoming) = {
        let mut inner = state.duels.lock();
        if let (Some(duel), Some(blobs)) = (&mut shown_duel, &shown_blobs) {
            duel.left.waveform = inner.waveforms.get(&blobs[0].1).cloned();
            duel.right.waveform = inner.waveforms.get(&blobs[1].1).cloned();
        }
        inner.shown_blobs = shown_blobs;
        state.ranking.publish(RankingViewModel {
            loaded: true,
            duel: shown_duel.clone(),
            ranking: ranking
                .tracks
                .into_iter()
                .map(|track| {
                    let local = track.on_device;
                    ranked(track, None, local)
                })
                .collect(),
            rated: ranking.rated,
            duels: ranking.duels,
        });
        let missing: Vec<(BlobId, PathBuf)> = shown_files
            .into_iter()
            .filter(|(blob, _)| !inner.waveforms.contains_key(blob))
            .collect();
        // Top up `upcoming` using temporary exclusions; tracks only enter
        // `recent` once actually shown.
        let mut excluded: HashSet<TrackId> = inner.recent.iter().cloned().collect();
        if let Some(duel) = &shown_duel {
            excluded.insert(duel.left.id.clone());
            excluded.insert(duel.right.id.clone());
        }
        for (left, right) in &inner.upcoming {
            excluded.insert(left.clone());
            excluded.insert(right.clone());
        }
        while inner.upcoming.len() < PREFETCH_DUELS {
            let Some((left, right)) = pick_fresh_duel(&candidates, &excluded, rand::random::<f64>)
            else {
                break;
            };
            excluded.insert(left.clone());
            excluded.insert(right.clone());
            inner.upcoming.push_back((left, right));
        }
        let upcoming: Vec<TrackId> = inner
            .upcoming
            .iter()
            .flat_map(|(left, right)| [left.clone(), right.clone()])
            .collect();
        (missing, upcoming)
    };
    if let Some(decoder) = state.decoder.get()
        && (!missing_shown.is_empty() || !upcoming.is_empty())
    {
        state.spawn_session_task(
            &tokio::runtime::Handle::current(),
            decode_and_prefetch(state.clone(), Arc::clone(decoder), missing_shown, upcoming),
        );
    }
    Ok(())
}

/// Decodes the currently shown duel's missing waveforms first (in parallel),
/// then prefetches the upcoming duels' waveforms sequentially so speculative
/// work never competes with what is on screen.
async fn decode_and_prefetch(
    state: AppState,
    decoder: Arc<dyn crate::files::importer::Importer>,
    shown: Vec<(BlobId, PathBuf)>,
    upcoming: Vec<TrackId>,
) {
    let mut shown = shown.into_iter();
    match (shown.next(), shown.next()) {
        (Some((b1, p1)), Some((b2, p2))) => {
            tokio::join!(
                decode_one(&state, &decoder, b1, p1),
                decode_one(&state, &decoder, b2, p2),
            );
        }
        (Some((blob, path)), None) => decode_one(&state, &decoder, blob, path).await,
        _ => {}
    }
    if upcoming.is_empty() {
        return;
    }
    let Ok(tracks) = state.library.catalog.rated_tracks(&upcoming).await else {
        return;
    };
    let blobs: Vec<BlobId> = tracks.iter().map(|track| track.blob_id).collect();
    let Ok(local) = state.library.local_files(&blobs).await else {
        return;
    };
    for blob in blobs {
        if let Some(path) = local.path(Some(&blob)) {
            decode_one(&state, &decoder, blob, path).await;
        }
    }
}

/// Decodes one audio blob if it is neither cached nor already in flight,
/// stores it in the cache, and updates the live view if it is currently shown.
async fn decode_one(
    state: &AppState,
    decoder: &Arc<dyn crate::files::importer::Importer>,
    blob: BlobId,
    path: PathBuf,
) {
    struct InFlightGuard<'a>(&'a DuelState, BlobId);
    impl Drop for InFlightGuard<'_> {
        fn drop(&mut self) {
            self.0.lock().in_flight.remove(&self.1);
        }
    }
    {
        let mut inner = state.duels.lock();
        if inner.waveforms.contains_key(&blob) || !inner.in_flight.insert(blob) {
            return;
        }
    }
    let _in_flight = InFlightGuard(&state.duels, blob);
    let Ok(_permit) = state.duels.permits.acquire().await else {
        return;
    };
    let decoder = Arc::clone(decoder);
    let decoded = tokio::task::spawn_blocking(move || decoder.waveform(&path, WAVEFORM_BARS)).await;
    let waveform: Arc<[u8]> = match decoded {
        Ok(Ok(Some(waveform))) => waveform.into(),
        Ok(Ok(None)) => return,
        Ok(Err(error)) => return log::debug!("waveform: {error}"),
        Err(error) => return log::warn!("waveform: {error}"),
    };
    let mut inner = state.duels.lock();
    if !inner.waveforms.contains_key(&blob) {
        if inner.waveform_order.len() >= WAVEFORM_CACHE_MAX
            && let Some(oldest) = inner.waveform_order.pop_front()
        {
            inner.waveforms.remove(&oldest);
        }
        inner.waveform_order.push_back(blob);
        inner.waveforms.insert(blob, Arc::clone(&waveform));
    }
    let matches: Vec<&TrackId> = inner
        .shown_blobs
        .iter()
        .flatten()
        .filter_map(|(track, shown_blob)| (*shown_blob == blob).then_some(track))
        .collect();
    if !matches.is_empty() {
        state.ranking.update(|view| {
            if let Some(duel) = &mut view.duel {
                for shown in [&mut duel.left, &mut duel.right] {
                    if matches.contains(&&shown.id) {
                        shown.waveform = Some(Arc::clone(&waveform));
                    }
                }
            }
        });
    }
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

struct LoadedDuel {
    duel: Duel,
    blobs: [(TrackId, BlobId); 2],
    files: Vec<(BlobId, PathBuf)>,
}

/// The two tracks with their covers, their audio blobs, and the local audio
/// files of those on this device; `None` if one was deleted meanwhile.
async fn duel(state: &AppState, left: TrackId, right: TrackId) -> AppResult<Option<LoadedDuel>> {
    let library = &state.library;
    let mut tracks = library.catalog.rated_tracks(&[left, right]).await?;
    if tracks.len() != 2 {
        return Ok(None);
    }
    let files: Vec<BlobId> = tracks
        .iter()
        .flat_map(|track| [track.cover_art, Some(track.blob_id)])
        .flatten()
        .collect();
    let local = library.local_files(&files).await?;
    let mut lookup = library.artwork_lookup();
    let files: Vec<(BlobId, PathBuf)> = tracks
        .iter()
        .filter_map(|track| Some((track.blob_id, local.path(Some(&track.blob_id))?)))
        .collect();
    let right = tracks.pop().expect("two tracks");
    let left = tracks.pop().expect("two tracks");
    let blobs = [
        (left.id.clone(), left.blob_id),
        (right.id.clone(), right.blob_id),
    ];
    let [left, right] = [left, right].map(|track| {
        let artwork = lookup.get(track.cover_art.as_ref(), &local);
        let on_device = local.path(Some(&track.blob_id)).is_some();
        ranked(track, artwork, on_device)
    });
    Ok(Some(LoadedDuel {
        duel: Duel { left, right },
        blobs,
        files,
    }))
}

fn ranked(track: RatedTrack, artwork: Option<Artwork>, local: bool) -> RankedTrackViewModel {
    RankedTrackViewModel {
        artist: track.artists.display(),
        artists: artist_links(&track.artists),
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
    let pool = if fresh.len() >= 2 {
        fresh
    } else {
        candidates.iter().collect()
    };
    pick_from_pool(&pool, &mut random)
}

/// Like [`pick_duel`], without falling back to `excluded` tracks: used to
/// choose disjoint upcoming pairs for prefetching.
fn pick_fresh_duel(
    candidates: &[DuelCandidate],
    excluded: &HashSet<TrackId>,
    mut random: impl FnMut() -> f64,
) -> Option<(TrackId, TrackId)> {
    let fresh: Vec<&DuelCandidate> = candidates
        .iter()
        .filter(|candidate| !excluded.contains(&candidate.id))
        .collect();
    pick_from_pool(&fresh, &mut random)
}

fn pick_from_pool(
    pool: &[&DuelCandidate],
    random: &mut impl FnMut() -> f64,
) -> Option<(TrackId, TrackId)> {
    if pool.len() < 2 {
        return None;
    }
    let anchor = weighted(pool, random, |candidate| {
        1.0 / (1.0 + f64::from(Elo::duels_of(candidate.elo)))
    })?;
    let rating = f64::from(Elo::rating_of(anchor.elo));
    let opponents: Vec<&DuelCandidate> = pool
        .iter()
        .copied()
        .filter(|candidate| candidate.id != anchor.id)
        .collect();
    let opponent = weighted(&opponents, random, |candidate| {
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
