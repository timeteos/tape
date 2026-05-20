from __future__ import annotations

from pathlib import Path
from datetime import datetime
from dataclasses import dataclass


from .engine import populate_mock_data


@dataclass(slots=True, frozen=True)
class Library:
    id: int
    name: str
    created_at: datetime
    db_path: Path
    last_synced: datetime

    def init_engine(self):
        pass

    def engine(self):
        pass

    @classmethod
    def mock(cls, size: int, *, name: str = "library") -> Library:
        db_dir = Path(__file__).resolve().parents[2] / ".data"
        db_dir.mkdir(parents=True, exist_ok=True)
        db_path = db_dir / f"{name}.db"
        populate_mock_data(db_path=db_path, artist_count=max(1, size // 10), reset=True)
        now = datetime.now().replace(microsecond=0)
        return cls(
            id=0,
            name=name,
            created_at=now,
            db_path=db_path,
            last_synced=now,
        )
