from __future__ import annotations

from datetime import datetime
from pathlib import Path
from dataclasses import dataclass

import uvicorn
from fastapi import FastAPI, HTTPException
from fastapi.responses import FileResponse


from .library import Library




@dataclass
class LibraryInfo:
    name: str
    address: str
    created_at: datetime


class Server:
    def __init__(self, lib: Library, host: str, port: int):
        self.lib = lib
        self.port = port
        self.host = host
        self.server: uvicorn.Server | None = None
        self.db_hash = hash(lib)
        self.code = "AB1243"

        app = FastAPI(title=f"Library transfer server: {self.lib.name}")

        @app.get("/info")
        def get_info() -> LibraryInfo:
            return LibraryInfo(
                name=self.lib.name,
                address=f"http://{self.host}:{self.port}",
                created_at=self.lib.created_at,                
            )
            

        @app.post("/challenge")
        def challenge(code: str) -> int:
            if code == self.code:
                return self.db_hash
            raise HTTPException(status_code=401, detail="wrong code")


        @app.get("/db/{challenge}")
        def get_db(challenge: int) -> FileResponse:
            if challenge == self.db_hash:
                return FileResponse(
                    path=self.lib.db_path,
                    filename=self.lib.db_path.name,
                    media_type="application/octet-stream",
                )
            raise HTTPException(status_code=401, detail="wrong challenge")

        self.app = app



    def run(self) -> None:
        config = uvicorn.Config(
            self.app,
            host=self.host,
            port=self.port,
            log_level="info",
        )
        self.server = uvicorn.Server(config)
        self.server.run()

    def stop(self) -> None:
        if self.server is None:
            return
        self.server.should_exit = True
