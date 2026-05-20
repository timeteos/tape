from dataclasses import dataclass
from datetime import timedelta


@dataclass(frozen=True, slots=True)
class Mock:
    name: str


@dataclass(frozen=True, slots=True)
class MockTrack(Mock):
    duration: timedelta


@dataclass(frozen=True, slots=True)
class MockAlbum(Mock):
    tracks: list[MockTrack]


@dataclass(frozen=True, slots=True)
class MockArtist(Mock):
    albums: list[MockAlbum]
