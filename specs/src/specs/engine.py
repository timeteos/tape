from __future__ import annotations

from datetime import date, datetime, timedelta
from pathlib import Path
from random import Random

import lorem
import turso
from sqlalchemy.schema import CreateTable

from tests.conftest import MockAlbum, MockArtist, MockTrack


_DEFAULT_DB_PATH = Path(__file__).resolve().parents[2] / ".data" / "specs.db"
_EXPERIMENTAL_FEATURES = "views,index_method"


def _default_db_path(db_path: str | Path | None = None) -> Path:
    resolved_path = Path(db_path or _DEFAULT_DB_PATH)
    resolved_path.parent.mkdir(parents=True, exist_ok=True)
    return resolved_path


def connect_local_db(db_path: str | Path | None = None) -> turso.Connection:
    return turso.connect(
        str(_default_db_path(db_path)),
        experimental_features=_EXPERIMENTAL_FEATURES,
    )


def _table_ddl() -> list[str]:
    from specs.schemas import Base

    statements: list[str] = []
    for table in Base.metadata.sorted_tables:
        ddl = str(CreateTable(table).compile(compile_kwargs={"literal_binds": True})).strip()
        statements.append(ddl.replace("CREATE TABLE ", "CREATE TABLE IF NOT EXISTS ", 1))
    return statements


def _schema_sql() -> list[str]:
    return [
        *_table_ddl(),
        "CREATE INDEX IF NOT EXISTS idx_tracks_artist_id ON tracks (artist_id)",
        "CREATE INDEX IF NOT EXISTS idx_tracks_album_id ON tracks (album_id)",
        "CREATE INDEX IF NOT EXISTS idx_albums_artist_id ON albums (artist_id)",
        "CREATE INDEX IF NOT EXISTS idx_track_tags_track_id ON track_tags (track_id)",
        "CREATE INDEX IF NOT EXISTS idx_track_tags_tag_id ON track_tags (tag_id)",
        "CREATE VIEW IF NOT EXISTS materialized_tracks_mv AS "
        "SELECT "
        "t.id, "
        "t.title, "
        "t.duration, "
        "t.artist_id, "
        "ar.name AS artist_name, "
        "t.album_id, "
        "CAST(NULL AS TEXT) AS album_name, "
        "t.audio_file_hash, "
        "t.artwork_file_hash, "
        "t.created_at, "
        "t.released, "
        "t.listenings "
        "FROM tracks t "
        "JOIN artists ar ON ar.id = t.artist_id",
        "CREATE VIEW IF NOT EXISTS materialized_tracks_view AS SELECT * FROM materialized_tracks_mv",
    ]


def create_db(db_path: str | Path | None = None, *, reset: bool = False) -> Path:
    resolved_path = _default_db_path(db_path)
    if reset and resolved_path.exists():
        resolved_path.unlink()

    conn = connect_local_db(resolved_path)
    try:
        cursor = conn.cursor()
        for statement in _schema_sql():
            cursor.execute(statement)
        conn.commit()
    finally:
        conn.close()

    return resolved_path


def _mock_artists(seed: int, artist_count: int) -> list[MockArtist]:
    rng = Random(seed)
    artists: list[MockArtist] = []
    for _ in range(artist_count):
        albums: list[MockAlbum] = []
        for _ in range(rng.randint(1, 3)):
            tracks = [
                MockTrack(
                    name=lorem.sentence().rstrip("."),
                    duration=timedelta(seconds=rng.randint(90, 420)),
                )
                for _ in range(rng.randint(3, 8))
            ]
            albums.append(
                MockAlbum(
                    name=lorem.sentence().rstrip("."),
                    tracks=tracks,
                )
            )
        artists.append(
            MockArtist(
                name=lorem.sentence().rstrip("."),
                albums=albums,
            )
        )
    return artists


def _tag_names(seed: int, count: int) -> list[str]:
    rng = Random(seed)
    tags: set[str] = set()
    while len(tags) < count:
        tags.add("-".join(lorem.sentence().rstrip(".").lower().split()[: rng.randint(1, 3)]))
    return sorted(tags)


def _hash_text(value: str) -> int:
    return sum((idx + 1) * ord(char) for idx, char in enumerate(value))


def populate_mock_data(
    db_path: str | Path | None = None,
    *,
    seed: int = 42,
    artist_count: int = 6,
    tag_count: int = 10,
    reset: bool = True,
) -> Path:
    resolved_path = create_db(db_path, reset=reset)
    conn = connect_local_db(resolved_path)
    try:
        cursor = conn.cursor()
        cursor.execute("DELETE FROM track_tags")
        cursor.execute("DELETE FROM operations")
        cursor.execute("DELETE FROM peers")
        cursor.execute("DELETE FROM tracks")
        cursor.execute("DELETE FROM albums")
        cursor.execute("DELETE FROM artists")
        cursor.execute("DELETE FROM tags")
        conn.commit()
    finally:
        conn.close()

    rng = Random(seed)
    artists = _mock_artists(seed, artist_count)
    tag_names = _tag_names(seed + 1, tag_count)
    now = datetime.now().replace(microsecond=0)

    conn = connect_local_db(resolved_path)
    try:
        cursor = conn.cursor()

        tag_ids: list[int] = []
        for tag_name in tag_names:
            cursor.execute(
                "INSERT INTO tags (name, last_used, created_at_ms) VALUES (?, ?, ?)",
                (tag_name, now.isoformat(sep=" "), now.isoformat(sep=" ")),
            )
            if cursor.lastrowid is not None:
                tag_ids.append(cursor.lastrowid)

        track_id = 1
        album_id = 1
        artist_id = 1
        operation_sequence = 1

        for artist in artists:
            sort_name = " ".join(reversed(artist.name.split())) if " " in artist.name else artist.name
            cursor.execute(
                "INSERT INTO artists (id, name, sort_name) VALUES (?, ?, ?)",
                (artist_id, artist.name, sort_name),
            )

            for album in artist.albums:
                release_date = date(2010 + (album_id % 10), (album_id % 12) + 1, ((album_id * 3) % 28) + 1)
                artwork_hash = _hash_text(f"album:{artist_id}:{album_id}:{album.name}")
                cursor.execute(
                    "INSERT INTO albums (id, name, artwork_file_hash, artist_id, released) VALUES (?, ?, ?, ?, ?)",
                    (album_id, album.name, artwork_hash, artist_id, release_date.isoformat()),
                )

                for disc_number, track in enumerate(album.tracks, start=1):
                    created_at = now - timedelta(days=track_id)
                    audio_hash = _hash_text(f"audio:{track.name}:{track_id}")
                    track_art_hash = artwork_hash
                    cursor.execute(
                        "INSERT INTO tracks (id, title, duration, disc_number, artist_id, album_id, audio_file_hash, artwork_file_hash, created_at, released, downloaded, listenings) "
                        "VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                        (
                            track_id,
                            track.name,
                            int(track.duration.total_seconds()),
                            disc_number,
                            artist_id,
                            album_id,
                            audio_hash,
                            track_art_hash,
                            created_at.isoformat(sep=" "),
                            release_date.isoformat(),
                            1,
                            rng.randint(0, 50),
                        ),
                    )

                    for tag_id in rng.sample(tag_ids, k=min(len(tag_ids), rng.randint(1, 3))):
                        cursor.execute(
                            "INSERT OR IGNORE INTO track_tags (tag_id, track_id) VALUES (?, ?)",
                            (tag_id, track_id),
                        )

                    cursor.execute(
                        "INSERT INTO operations (device_id, sequence, timestamp_ms, payload) VALUES (?, ?, ?, json(?))",
                        (
                            1,
                            operation_sequence,
                            created_at.isoformat(sep=" "),
                            '{"type":"track_created","track_id":%d}' % track_id,
                        ),
                    )
                    operation_sequence += 1
                    track_id += 1

                album_id += 1

            artist_id += 1

        cursor.execute(
            "INSERT INTO peers (node_id, device_id, last_device_name, last_replication_address, last_pairing_address, last_seen_at_ms, last_reachable_at_ms, last_error) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
            (1, 1, 1001, 2001, 3001, int(now.timestamp() * 1000), int(now.timestamp() * 1000), 0),
        )

        conn.commit()
    finally:
        conn.close()

    return resolved_path
