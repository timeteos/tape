//! Browsing identity SQL, evaluated only when projection writes metadata.
//! The blank-name predicate is also used to format presentation labels.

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

// Real album IDs contain a NUL; virtual IDs use hex-encoded names.
pub(crate) fn album_key(artist: &str, album: &str, album_artist: &str) -> String {
    let credit = format!("COALESCE({album_artist}, {artist})");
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
