//! Browsing identity SQL, evaluated only when projection writes metadata.
//! The blank-name predicate is also used to format presentation labels.

use tape_core::ops::MAX_TRACK_ARTISTS;

pub(crate) const UNKNOWN_ARTIST_ID: &str = "unknown-artist";

// Real artist IDs start with `artist:`; these virtual identities cannot collide.
pub(crate) fn blank_name(name: &str) -> String {
    format!("trim({name}, ' ' || char(9) || char(10) || char(13)) = ''")
}

pub(crate) fn artist_key(name: &str) -> String {
    format!(
        "CASE WHEN {} THEN 'unknown-artist' ELSE 'artist:' || {name} END",
        blank_name(name)
    )
}

/// The browsing id of a track's artist (a name, never blank).
pub(crate) fn artist_id(name: &str) -> String {
    format!("artist:{name}")
}

/// The slot `n` (1 to `MAX_TRACK_ARTISTS`) column `column` of `tracks`.
pub(crate) fn slot(column: &str, n: usize) -> String {
    format!("{column}_{n}")
}

/// A condition on the track named `track` (a table alias): one of its slots
/// holds one of the artist ids. `placeholders` gives the list of values to
/// put in each slot's `IN (…)`, called once per slot (anonymous `?` need
/// binding once per use). One `artist_id_n IN (…)` per slot, ORed, because
/// Turso runs that as one index search per slot, where `? IN (artist_id_1, …)`
/// scans the table.
pub(crate) fn names_artist(track: &str, mut placeholders: impl FnMut() -> String) -> String {
    any_slot(track, |column| format!("{column} IN ({})", placeholders()))
}

/// [`names_artist`] for one id, which `id` is an expression of (`?1`, a column
/// of another table).
pub(crate) fn names_artist_eq(track: &str, id: &str) -> String {
    any_slot(track, |column| format!("{column} = {id}"))
}

fn any_slot(track: &str, mut condition: impl FnMut(&str) -> String) -> String {
    let conditions: Vec<String> = (1..=MAX_TRACK_ARTISTS)
        .map(|n| condition(&format!("{track}.{}", slot("artist_id", n))))
        .collect();
    format!("({})", conditions.join(" OR "))
}

/// `tracks` as one row per (track, artist it names): the track (`track_id`),
/// the artist's id and name (`artist_key`, `artist_name`) and the columns file
/// counts read. A derived table named `alias`, where a collection is an
/// artist. With `only` (the values of an `IN (…)`), just those artists' rows,
/// found by the slot indexes instead of reading the table.
pub(crate) fn artist_tracks(alias: &str, only: Option<&str>) -> String {
    let rows: Vec<String> = (1..=MAX_TRACK_ARTISTS)
        .map(|n| {
            let id = slot("artist_id", n);
            let filter = match only {
                Some(values) => format!("{id} IN ({values})"),
                None => format!("{id} IS NOT NULL"),
            };
            format!(
                "SELECT id AS track_id, {id} AS artist_key, {} AS artist_name, on_device, size, blob_id \
                 FROM tracks WHERE {filter}",
                slot("artist", n)
            )
        })
        .collect();
    format!("({}) AS {alias}", rows.join(" UNION ALL "))
}

/// The album credit of a row of `tracks`: its album artist, else its first
/// artist. What lists show and sort by, and what albums group under.
pub(crate) const CREDIT: &str = "COALESCE(tracks.album_artist, tracks.artist_1)";
/// The browsing id of [`CREDIT`].
pub(crate) const CREDIT_ID: &str = "COALESCE(tracks.album_artist_id, tracks.artist_id_1)";

// Real album IDs contain a NUL; virtual IDs use hex-encoded names.
pub(crate) fn album_key(artist: &str, album: &str, album_artist: &str) -> String {
    let credit = format!("COALESCE({album_artist}, {artist}, '')");
    let artist_id = artist_key(&credit);
    let blank = blank_name(&credit);
    let blank_album = blank_name(album);
    format!(
        "CASE WHEN {album} IS NULL OR {blank_album} THEN 'unknown-album:' || hex({artist_id}) WHEN {blank} THEN 'unknown-artist-album:' || hex({album}) ELSE {credit} || char(0) || {album} END"
    )
}

/// Display missing metadata consistently without changing stored names.
pub(crate) fn artist_label(name: &str) -> String {
    format!(
        "CASE WHEN {name} IS NULL OR {} THEN 'Unknown artist' ELSE {name} END",
        blank_name(name)
    )
}

pub(crate) fn album_label(name: &str) -> String {
    format!(
        "CASE WHEN {name} IS NULL OR {} THEN 'Unknown album' ELSE {name} END",
        blank_name(name)
    )
}

/// Whether `album` is a virtual unknown-album group (never contains NUL).
pub(crate) fn is_unknown_album(album: &str) -> bool {
    !album.contains('\0') && album.starts_with("unknown-album:")
}

/// Loose tracks in an unknown-album group keep their individual artwork.
pub(crate) fn shares_artwork(album: &str) -> bool {
    !is_unknown_album(album)
}
