use std::collections::BTreeMap;

use tape_core::tracklist::{
    At as TracklistAt, ShuffledGenerator, SliceGenerator, TrackList, TrackListGenerator,
    TrackListPosition,
};
use tape_core::{Track, TrackId};

use crate::{LibraryGroupBy, LibraryViewQuery, TracklistEntryKind};

use super::state::TrackMetadata;

#[derive(Debug, Copy, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct TrackKey(pub(crate) usize);

#[derive(Debug, Clone, PartialEq, Eq)]
enum TracklistGroupScope {
    WholeView,
    Album {
        album_id: Option<tape_core::AlbumId>,
        album_title: Option<String>,
    },
    Artist {
        artist_id: tape_core::ArtistId,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AppTrackListGenerator {
    Sequential(SliceGenerator<TrackKey>),
    Shuffled(ShuffledGenerator<TrackKey>),
}

pub(crate) type AppTrackList = TrackList<TrackKey, AppTrackListGenerator>;

impl TrackListGenerator<TrackKey> for AppTrackListGenerator {
    fn len(&self) -> usize {
        match self {
            Self::Sequential(generator) => generator.len(),
            Self::Shuffled(generator) => generator.len(),
        }
    }

    fn track_at(&self, index: usize) -> Option<TrackKey> {
        match self {
            Self::Sequential(generator) => generator.track_at(index),
            Self::Shuffled(generator) => generator.track_at(index),
        }
    }
}

pub(crate) fn build_track_lookup(
    tracks: &[Track],
) -> (Vec<TrackMetadata>, BTreeMap<TrackId, TrackKey>) {
    let catalog = tracks
        .iter()
        .map(|track| TrackMetadata {
            id: track.id.clone(),
            title: track.title.clone(),
            artist: track.artist_name.clone(),
        })
        .collect::<Vec<_>>();

    let by_id = catalog
        .iter()
        .enumerate()
        .map(|(index, metadata)| (metadata.id.clone(), TrackKey(index)))
        .collect();

    (catalog, by_id)
}

pub(crate) fn tracklist_entry_kind(position: Option<TrackListPosition>) -> TracklistEntryKind {
    match position.map(|position| position.at) {
        Some(TracklistAt::History) => TracklistEntryKind::History,
        Some(TracklistAt::Added) => TracklistEntryKind::Manual,
        Some(TracklistAt::Generated) => TracklistEntryKind::Generated,
        None => TracklistEntryKind::Current,
    }
}

pub(crate) fn build_tracklist_from_view(
    tracks: &[Track],
    track_keys_by_id: &BTreeMap<TrackId, TrackKey>,
    selected_track_id: &TrackId,
    view: &LibraryViewQuery,
    shuffling: bool,
) -> Option<AppTrackList> {
    let selected_track = tracks.iter().find(|track| &track.id == selected_track_id)?;
    let group_scope = group_scope_for_track(selected_track, view.group_by);
    let scoped_tracks = filter_tracks_for_group_scope(tracks, &group_scope);
    let scoped_track_keys = scoped_tracks
        .iter()
        .map(|track| track_keys_by_id.get(&track.id).copied())
        .collect::<Option<Vec<_>>>()?;
    let selected_track_key = track_keys_by_id.get(selected_track_id).copied()?;
    let selected_index = scoped_track_keys
        .iter()
        .position(|track_key| *track_key == selected_track_key)?;

    let generator = if shuffling {
        AppTrackListGenerator::Shuffled(ShuffledGenerator::new(
            scoped_track_keys,
            selected_index,
            rand::random::<u64>(),
        )?)
    } else {
        AppTrackListGenerator::Sequential(SliceGenerator::new(scoped_track_keys))
    };

    let mut tracklist = TrackList::new(generator);
    let click_index = if shuffling { 0 } else { selected_index };
    tracklist.click(click_index, TracklistAt::Generated)?;
    Some(tracklist)
}

fn group_scope_for_track(track: &Track, group_by: LibraryGroupBy) -> TracklistGroupScope {
    match group_by {
        LibraryGroupBy::Track => TracklistGroupScope::WholeView,
        LibraryGroupBy::Album => TracklistGroupScope::Album {
            album_id: track.album_id.clone(),
            album_title: track.album_title.clone(),
        },
        LibraryGroupBy::Artist => TracklistGroupScope::Artist {
            artist_id: track.artist_id.clone(),
        },
    }
}

fn filter_tracks_for_group_scope(
    tracks: &[Track],
    group_scope: &TracklistGroupScope,
) -> Vec<Track> {
    tracks
        .iter()
        .filter(|track| matches_group_scope(track, group_scope))
        .cloned()
        .collect()
}

fn matches_group_scope(track: &Track, group_scope: &TracklistGroupScope) -> bool {
    match group_scope {
        TracklistGroupScope::WholeView => true,
        TracklistGroupScope::Album {
            album_id,
            album_title,
        } => match (&track.album_id, album_id) {
            (Some(left), Some(right)) => left == right,
            _ => normalized_optional(&track.album_title) == normalized_optional(album_title),
        },
        TracklistGroupScope::Artist { artist_id } => &track.artist_id == artist_id,
    }
}

fn normalized(value: &str) -> String {
    value.to_lowercase()
}

fn normalized_optional(value: &Option<String>) -> String {
    value.as_deref().map(normalized).unwrap_or_default()
}
