from datetime import timedelta, datetime, date

from dataclasses import dataclass


@dataclass(frozen=True, slots=True)
class Tag:
    id: int
    name: str
    last_used: datetime
    created_at_ms: datetime


@dataclass(frozen=True, slots=True)
class TrackView:
    id: int
    title: str
    duration: timedelta
    artist_id: int
    artist_name: str
    album_id: int | None
    album_name: str | None
    created_at: datetime
    released: date
    tags: list[Tag]
    listenings: int = 0
