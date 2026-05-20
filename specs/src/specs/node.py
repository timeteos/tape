from __future__ import annotations

import asyncio
from dataclasses import dataclass, field
from datetime import datetime
from pathlib import Path
from typing import Self

import httpx

from .library import Library
from .server import Server, LibraryInfo


@dataclass
class Node:
    name: str
    active_library: Library | None = None
    libraries: list[Library] = field(default_factory=list)
    server: Server | None = None
    task: asyncio.Task[None] | None = None

    def init(self, size: int) -> Self:
        lib = Library.mock(size=size, name=self.name)
        self.active_library = lib
        lib.init_engine()
        self.libraries.append(lib)
        return self

    @property
    def port(self) -> int:
        return 8000 if self.name == "foo" else 8001

    @property
    def host(self) -> str:
        return "127.0.0.1"

    async def advertise(self) -> str:
        assert self.active_library
        self.server = Server(lib=self.active_library, host=self.host, port=self.port)
        self.task = asyncio.create_task(asyncio.to_thread(self.server.run))
        await asyncio.sleep(0.1)
        return self.server.code

    async def stop(self) -> None:
        if self.server is None or self.task is None:
            return
        self.server.stop()
        await self.task
        self.server = None
        self.task = None

    async def listen(self) -> list[LibraryInfo]:
        return []

    async def replicate(self, origin: LibraryInfo, code: str) -> Library:
        async with httpx.AsyncClient() as client:
            challenge_response = await client.post(f"{origin.address}/challenge", params={"code": code})
            challenge_response.raise_for_status()
            response = await client.get(f"{origin.address}/db/{int(challenge_response.content)}")
            response.raise_for_status()

        db_dir = Path(__file__).resolve().parents[2] / ".data"
        db_dir.mkdir(parents=True, exist_ok=True)
        db_path = db_dir / f"{self.name}-replica.db"
        db_path.write_bytes(response.content)

        now = datetime.now().replace(microsecond=0)
        lib = Library(
            id=len(self.libraries),
            name=f"{origin.name}-replica",
            created_at=origin.created_at,
            db_path=db_path,
            last_synced=now,
        )
        self.active_library = lib
        self.libraries.append(lib)
        # run a sql query to set `downloaded` to false for every track
        return lib
