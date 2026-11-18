use super::*;
use gpui::{point, px};
use tape_app::{
    AlbumViewModel, AlbumsViewModel, ListingFilter, ListingMetadata, ListingWindow,
    TracksViewModel, default_album_sort, default_track_sort, tag_track_sort,
};

fn at(y: f32) -> Point<Pixels> {
    point(px(0.), px(y))
}

fn tag(n: u32) -> TagId {
    TagId::from(n.to_string())
}

fn tracks(tags: Option<Vec<TagId>>, sort: TrackSortSpec, local_only: bool) -> CatalogViewModel {
    CatalogViewModel::Tracks(TracksViewModel {
        window: ListingWindow {
            metadata: ListingMetadata {
                filter: ListingFilter { tags, local_only },
                ..Default::default()
            },
            ..Default::default()
        },
        sort,
    })
}

fn albums() -> CatalogViewModel {
    CatalogViewModel::Albums(AlbumsViewModel {
        sort: default_album_sort(),
        ..Default::default()
    })
}

fn album_page() -> CatalogViewModel {
    CatalogViewModel::Album(AlbumViewModel {
        id: AlbumId::from("album"),
        name: String::new(),
        artist_name: String::new(),
        year: None,
        artwork_path: None,
        cover: None,
        files: Default::default(),
        tracks: Vec::new(),
        discs: Vec::new(),
    })
}

fn tracks_offset(scroll: &ListingScroll) -> Point<Pixels> {
    scroll.tracks.0.borrow().base_handle.offset()
}

fn scroll_tracks(scroll: &ListingScroll, offset: Point<Pixels>) {
    scroll.tracks.0.borrow().base_handle.set_offset(offset);
}

#[test]
fn a_tag_selection_keeps_its_own_position() {
    let mut scroll = ListingScroll::default();
    let library = tracks(None, default_track_sort(), false);
    let selected = tracks(Some(vec![tag(1)]), default_track_sort(), false);
    scroll.show(&library);
    scroll_tracks(&scroll, at(-500.));
    scroll.show(&selected);
    assert_eq!(tracks_offset(&scroll), at(0.));
    scroll_tracks(&scroll, at(-80.));
    scroll.show(&library);
    assert_eq!(tracks_offset(&scroll), at(-500.));
    scroll.show(&selected);
    assert_eq!(tracks_offset(&scroll), at(-80.));
}

#[test]
fn another_sort_goes_to_the_top_and_new_rows_stay() {
    let mut scroll = ListingScroll::default();
    scroll.show(&tracks(None, default_track_sort(), false));
    scroll_tracks(&scroll, at(-500.));
    scroll.show(&tracks(None, default_track_sort(), false));
    assert_eq!(tracks_offset(&scroll), at(-500.));
    scroll.show(&tracks(None, tag_track_sort(), false));
    assert_eq!(tracks_offset(&scroll), at(0.));
}

#[test]
fn a_page_leaves_the_listing_where_it_was() {
    let mut scroll = ListingScroll::default();
    scroll.show(&albums());
    scroll.albums.0.borrow().base_handle.set_offset(at(-300.));
    scroll.show(&album_page());
    assert_eq!(scroll.page.offset(), at(0.));
    scroll.show(&albums());
    assert_eq!(scroll.albums.0.borrow().base_handle.offset(), at(-300.));
}

#[test]
fn a_position_under_another_order_is_dropped() {
    let mut scroll = ListingScroll::default();
    scroll.show(&tracks(None, default_track_sort(), false));
    scroll_tracks(&scroll, at(-500.));
    scroll.show(&tracks(Some(vec![tag(1)]), default_track_sort(), false));
    scroll.show(&tracks(None, default_track_sort(), true));
    assert_eq!(tracks_offset(&scroll), at(0.));
}

#[test]
fn show_says_whether_the_rows_shown_changed() {
    let mut scroll = ListingScroll::default();
    let library = tracks(None, default_track_sort(), false);
    assert!(scroll.show(&library));
    // New rows of the same view, in the same order: the same rows.
    assert!(!scroll.show(&library));
    assert!(scroll.show(&tracks(None, tag_track_sort(), false)));
    assert!(scroll.show(&tracks(Some(vec![tag(1)]), tag_track_sort(), false)));
    assert!(scroll.show(&album_page()));
    assert!(!scroll.show(&album_page()));
}
