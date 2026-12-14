import re
import subprocess
import time
from io import BytesIO
from pathlib import Path
from tempfile import TemporaryDirectory
from typing import Annotated
from zipfile import ZIP_DEFLATED, ZipFile

from PIL import Image, ImageChops
from pydantic import BaseModel, Field

from .devices import capture, thumbnail
from .scenario import Action, Finish, Goal, Network, NetworkProfile, Scenario, TypeText

INVITATION = re.compile(r"[0-9A-HJKMNP-TV-Z]{4}(?:-[0-9A-HJKMNP-TV-Z]{4}){2}")


class RecordedAction(BaseModel):
    goal: str
    network: NetworkProfile
    from_device: str
    before: str
    screenshot: str
    action: Annotated[Action, Field(discriminator="kind")]


def save_recording(target: Path, scenario: Scenario, artifacts: Path) -> None:
    """Publish a complete run atomically, retaining only what replay consumes."""
    trace = Replay(artifacts / "trace.jsonl")
    target.parent.mkdir(parents=True, exist_ok=True)
    with TemporaryDirectory(dir=target.parent) as directory:
        tmp = Path(directory) / target.name
        with ZipFile(tmp, "w", compression=ZIP_DEFLATED) as archive:
            archive.writestr("scenario.json", scenario.model_dump_json(indent=2))
            archive.writestr(
                "trace.jsonl", "".join(a.model_dump_json() + "\n" for a in trace.actions)
            )
            frames = {a.before for a in trace.actions}
            frames.update(a.screenshot for a in trace.actions if isinstance(a.action, Finish))
            for name in sorted(frames):
                with archive.open(name, "w") as stream:
                    thumbnail((artifacts / name).read_bytes()).save(stream, format="PNG")
        tmp.replace(target)


class Replay:
    def __init__(self, path: Path, archive: ZipFile | None = None) -> None:
        self.path = path
        self.archive = archive
        data = archive.read("trace.jsonl") if archive else path.read_bytes()
        self.actions = [
            RecordedAction.model_validate_json(line) for line in data.splitlines() if line.strip()
        ]
        if not self.actions:
            raise ValueError("the trace contains no actions")
        self.index = 0

    def next(self, goal: Goal, device: str) -> RecordedAction:
        if self.index == len(self.actions):
            raise ValueError("the recorded trace ended before the scenario did")
        entry = self.actions[self.index]
        if (entry.goal, entry.from_device) != (goal.task, device):
            raise ValueError(
                f"recorded action {self.index + 1} does not match the current goal and device"
            )
        self.index += 1
        return entry

    def prepare(
        self,
        goal: Goal,
        device: str,
        devices: dict[str, str],
        screen: bytes,
        other: tuple[str, bytes] | None,
        profile: NetworkProfile,
    ) -> tuple[RecordedAction, bytes]:
        entry = self.next(goal, device)
        action = entry.action
        expected = action.profile if isinstance(action, Network) else profile
        if entry.network != expected:
            raise ValueError(f"network mismatch at recorded action {self.index}")
        screen = self.checkpoint(
            devices[device],
            entry.before,
            screen,
            tolerance=120 if isinstance(action, Finish) else 240,
        )
        if isinstance(action, TypeText) and other and INVITATION.fullmatch(action.text):
            source, reference = other
            entry.action = TypeText(kind="type", text=read_invitation(devices[source], reference))
        return entry, screen

    def checkpoint(
        self,
        container: str,
        filename: str,
        screenshot: bytes,
        *,
        tolerance: int = 120,
    ) -> bytes:
        if Path(filename).name != filename or not filename.endswith(".png"):
            raise ValueError(f"invalid screenshot filename: {filename!r}")
        expected = thumbnail(
            self.archive.read(filename)
            if self.archive
            else (self.path.parent / filename).read_bytes()
        )
        deadline = time.monotonic() + 40
        while (
            sum(ImageChops.difference(expected, thumbnail(screenshot)).histogram()[25:]) > tolerance
        ):
            if time.monotonic() >= deadline:
                raise RuntimeError(f"replay screen diverged from {filename}")
            time.sleep(0.20)
            screenshot = capture(container)
        return screenshot


def read_invitation(container: str, screenshot: bytes) -> str:
    image = BytesIO()
    with Image.open(BytesIO(screenshot)) as screen:
        screen.resize((2560, 1600)).save(image, format="PNG")
    result = subprocess.run(
        [
            "docker",
            "exec",
            "-i",
            container,
            "tesseract",
            "stdin",
            "stdout",
            "--psm",
            "11",
        ],
        input=image.getvalue(),
        capture_output=True,
        timeout=15,
        check=True,
    )
    text = result.stdout.decode().upper().replace("–", "-").replace("—", "-")
    text = text.translate(str.maketrans({"O": "0", "I": "1", "L": "1"}))
    text = re.sub(r"\s*-\s*", "-", text)
    codes = set(INVITATION.findall(text))
    if len(codes) != 1:
        raise RuntimeError("replay could not read one pairing invitation from the other device")
    return codes.pop()
