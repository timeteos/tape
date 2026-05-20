from datetime import timedelta, datetime, date

from dataclasses import dataclass

from .node import Node
from .views import TrackView, Tag

@dataclass
class App:
    node: Node

    async def get_track_view(self, offset: int = 0, size: int = 1024, filter_tag: set[Tag] | None = None) -> list[TrackView]:
        # make a db request onto the materialized view
        if not self.node.active_library:
            raise Exception("should not be possible to call this method in Rust, as if no active lib the app exposes different commands")
        async with self.node.active_library.engine() as session:
            pass
    
