use tape_core::Track;

use crate::{
    AlbumSortAttribute, AlbumViewModel, Group, LibraryGroupBy, LibraryHeaderViewModel,
    TrackSortAttribute,
};

pub(crate) fn sort_albums(
    albums: &mut [AlbumViewModel],
    attribute: AlbumSortAttribute,
    ascending: bool,
) {
    albums.sort_by(|a, b| {
        let ordering = match attribute {
            AlbumSortAttribute::Name => a
                .album_title
                .to_lowercase()
                .cmp(&b.album_title.to_lowercase()),
            AlbumSortAttribute::Artist => a
                .artist_name
                .to_lowercase()
                .cmp(&b.artist_name.to_lowercase())
                .then_with(|| {
                    a.album_title
                        .to_lowercase()
                        .cmp(&b.album_title.to_lowercase())
                }),
        };
        if ascending {
            ordering
        } else {
            ordering.reverse()
        }
    });
}

#[allow(dead_code)]
pub(crate) fn sort_tracks(tracks: &mut [Track], attribute: TrackSortAttribute, ascending: bool) {
    tracks.sort_by(|left, right| {
        let order = match attribute {
            TrackSortAttribute::Title => normalized(&left.title).cmp(&normalized(&right.title)),
            TrackSortAttribute::Album => normalized_optional(&left.album_title)
                .cmp(&normalized_optional(&right.album_title))
                .then_with(|| normalized(&left.title).cmp(&normalized(&right.title))),
            TrackSortAttribute::Artist => normalized(&left.artist_name)
                .cmp(&normalized(&right.artist_name))
                .then_with(|| normalized(&left.title).cmp(&normalized(&right.title))),
            TrackSortAttribute::Duration => left
                .duration_seconds
                .unwrap_or_default()
                .cmp(&right.duration_seconds.unwrap_or_default())
                .then_with(|| normalized(&left.title).cmp(&normalized(&right.title))),
        };

        if ascending { order } else { order.reverse() }
    });
}

pub(crate) fn build_library_header(group_by: LibraryGroupBy) -> LibraryHeaderViewModel {
    LibraryHeaderViewModel {
        groups: [
            Group::Track {
                selected: group_by == LibraryGroupBy::Track,
            },
            Group::Album {
                selected: group_by == LibraryGroupBy::Album,
            },
            Group::Artist {
                selected: group_by == LibraryGroupBy::Artist,
            },
        ],
    }
}

pub(crate) fn format_seconds(value_seconds: u64) -> String {
    let minutes = value_seconds / 60;
    let seconds = value_seconds % 60;
    format!("{minutes:02}:{seconds:02}")
}

fn normalized(value: &str) -> String {
    value.to_lowercase()
}

fn normalized_optional(value: &Option<String>) -> String {
    value.as_deref().map(normalized).unwrap_or_default()
}
