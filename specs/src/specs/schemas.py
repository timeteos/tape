from __future__ import annotations

from datetime import date, datetime, timedelta
from typing import Any

from sqlalchemy import JSON, Boolean, Date, DateTime, ForeignKey, Integer, String
from sqlalchemy.orm import DeclarativeBase, Mapped, mapped_column
from sqlalchemy.types import TypeDecorator


class Base(DeclarativeBase):
    pass


class IntervalSeconds(TypeDecorator):
    """Store timedeltas as integer seconds."""

    impl = Integer
    cache_ok = True

    def process_bind_param(self, value: Any, dialect: Any) -> int | None:
        if value is None:
            return None
        return int(value.total_seconds())

    def process_result_value(self, value: Any, dialect: Any) -> timedelta | None:
        if value is None:
            return None
        return timedelta(seconds=value)


### Library Content


class Track(Base):
    __tablename__ = "tracks"

    id: Mapped[int] = mapped_column(Integer, primary_key=True)
    title: Mapped[str] = mapped_column(String, nullable=False)
    duration: Mapped[timedelta] = mapped_column(IntervalSeconds(), nullable=False)
    disc_number: Mapped[int | None] = mapped_column(Integer, nullable=True)
    artist_id: Mapped[int] = mapped_column(ForeignKey("artists.id"), nullable=False)
    album_id: Mapped[int | None] = mapped_column(ForeignKey("albums.id"), nullable=True)
    audio_file_hash: Mapped[int] = mapped_column(Integer, nullable=False)
    artwork_file_hash: Mapped[int] = mapped_column(Integer, nullable=False)
    created_at: Mapped[datetime] = mapped_column(DateTime, nullable=False)
    released: Mapped[date] = mapped_column(Date, nullable=False)
    downloaded: Mapped[bool] = mapped_column(Boolean, nullable=False, default=False)
    listenings: Mapped[int] = mapped_column(Integer, nullable=False, default=0)


class Artist(Base):
    __tablename__ = "artists"

    id: Mapped[int] = mapped_column(Integer, primary_key=True)
    name: Mapped[str] = mapped_column(String, nullable=False)
    sort_name: Mapped[str] = mapped_column(String, nullable=False)


class Album(Base):
    __tablename__ = "albums"

    id: Mapped[int] = mapped_column(Integer, primary_key=True)
    name: Mapped[str] = mapped_column(String, nullable=False)
    artwork_file_hash: Mapped[int] = mapped_column(Integer, nullable=False)
    artist_id: Mapped[int] = mapped_column(ForeignKey("artists.id"), nullable=False)
    released: Mapped[date] = mapped_column(Date, nullable=False)


class MaterializedTracks(Base):
    __tablename__ = "materialized_tracks"

    id: Mapped[int] = mapped_column(Integer, primary_key=True)
    title: Mapped[str] = mapped_column(String, nullable=False)
    duration: Mapped[timedelta] = mapped_column(IntervalSeconds(), nullable=False)
    artist_id: Mapped[int] = mapped_column(Integer, nullable=False)
    artist_name: Mapped[str] = mapped_column(String, nullable=False)
    album_id: Mapped[int | None] = mapped_column(Integer, nullable=True)
    album_name: Mapped[str | None] = mapped_column(String, nullable=True)
    audio_file_hash: Mapped[int] = mapped_column(Integer, nullable=False)
    artwork_file_hash: Mapped[int] = mapped_column(Integer, nullable=False)
    created_at: Mapped[datetime] = mapped_column(DateTime, nullable=False)
    released: Mapped[date] = mapped_column(Date, nullable=False)
    listenings: Mapped[int] = mapped_column(Integer, nullable=False, default=0)


class Tags(Base):
    __tablename__ = "tags"

    id: Mapped[int] = mapped_column(Integer, primary_key=True)
    name: Mapped[str] = mapped_column(String, nullable=False, unique=True)
    last_used: Mapped[datetime] = mapped_column(DateTime, nullable=False)
    created_at_ms: Mapped[datetime] = mapped_column(DateTime, nullable=False)


class TrackTags(Base):
    __tablename__ = "track_tags"

    tag_id: Mapped[int] = mapped_column(ForeignKey("tags.id"), primary_key=True)
    track_id: Mapped[int] = mapped_column(ForeignKey("tracks.id"), primary_key=True)


### Library Utils


class Peers(Base):
    __tablename__ = "peers"

    node_id: Mapped[int] = mapped_column(Integer, primary_key=True)
    device_id: Mapped[int] = mapped_column(Integer, nullable=False)
    last_device_name: Mapped[int] = mapped_column(Integer, nullable=False)
    last_replication_address: Mapped[int] = mapped_column(Integer, nullable=False)
    last_pairing_address: Mapped[int] = mapped_column(Integer, nullable=False)
    last_seen_at_ms: Mapped[int] = mapped_column(Integer, nullable=False)
    last_reachable_at_ms: Mapped[int] = mapped_column(Integer, nullable=False)
    last_error: Mapped[int] = mapped_column(Integer, nullable=False)


# https://docs.turso.tech/sql-reference/data-types#built-in-custom-types
class Operations(Base):
    __tablename__ = "operations"

    device_id: Mapped[int] = mapped_column(Integer, primary_key=True)
    sequence: Mapped[int] = mapped_column(Integer, primary_key=True)
    timestamp_ms: Mapped[datetime] = mapped_column(DateTime, nullable=False)
    payload: Mapped[dict[str, Any] | list[Any]] = mapped_column(JSON, nullable=False)
