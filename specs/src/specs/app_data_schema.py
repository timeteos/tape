from datetime import datetime


from sqlalchemy.orm import DeclarativeBase


class Base(DeclarativeBase):
    pass


### Libraries Data


class Library(Base):
    id: int
    name: str
    created_at: datetime
    db_path: str
    last_synced: datetime
