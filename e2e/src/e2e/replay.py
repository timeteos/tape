import re
import subprocess
import time
from io import BytesIO
from pathlib import Path
from tempfile import TemporaryDirectory
from zipfile import ZIP_DEFLATED, ZipFile

from PIL import Image, ImageChops
from pydantic import BaseModel

from .devices import capture, thumbnail
from .scenario import (
    Action,
    AssertVisible,
    Finish,
    Goal,
    Network,
    NetworkProfile,
    Region,
    Scenario,
    TypeText,
    Wait,
)

INVITATION = re.compile(r"[0-9A-HJKMNP-TV-Z]{4}(?:-[0-9A-HJKMNP-TV-Z]{4}){2}")


class RecordedAction(BaseModel):
    goal: str
    network: NetworkProfile
    from_device: str
    before: str
    action: Action


def crop(frame: Image.Image, region: Region) -> Image.Image:
    return frame.crop(
        (
            region.left * frame.width // 1000,
            region.top * frame.height // 1000,
            (region.right * frame.width + 999) // 1000,
            (region.bottom * frame.height + 999) // 1000,
        )
    )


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
            for entry in trace.actions:
                with archive.open(entry.before, "w") as stream:
                    trace.expected(entry).save(stream, format="PNG")
        tmp.replace(target)


class Replay:
    def __init__(self, path: Path, archive: ZipFile | None = None) -> None:
        self.path = path
        self.archive = archive
        data = archive.read("trace.jsonl") if archive else path.read_bytes()
        # Waits describe how often the live agent looked, not what it verified.
        self.actions: list[RecordedAction] = []
        for line in data.splitlines():
            if line.strip():
                entry = RecordedAction.model_validate_json(line)
                if not isinstance(entry.action, Wait):
                    self.actions.append(entry)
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
        other: tuple[str, bytes] | None,
        profile: NetworkProfile,
        artifacts: Path,
    ) -> tuple[RecordedAction, bytes]:
        entry = self.next(goal, device)
        action = entry.action
        expected = action.profile if isinstance(action, Network) else profile
        if entry.network != expected:
            raise ValueError(f"network mismatch at recorded action {self.index}")
        screen = self.checkpoint(devices[device], entry, artifacts)
        if isinstance(action, TypeText) and other and INVITATION.fullmatch(action.text):
            source, reference = other
            entry.action = action.model_copy(
                update={"text": read_invitation(devices[source], reference)}
            )
        return entry, screen

    def expected(self, entry: RecordedAction) -> Image.Image:
        filename = entry.before
        if Path(filename).name != filename or not filename.endswith(".png"):
            raise ValueError(f"invalid screenshot filename: {filename!r}")
        assert not isinstance(entry.action, Wait)
        if self.archive:
            with Image.open(BytesIO(self.archive.read(filename))) as image:
                return image.convert("L")
        return crop(thumbnail((self.path.parent / filename).read_bytes()), entry.action.region)

    def checkpoint(self, container: str, entry: RecordedAction, artifacts: Path) -> bytes:
        action = entry.action
        assert not isinstance(action, Wait)
        expected = self.expected(entry)
        deadline = time.monotonic() + 120
        while True:
            screenshot = capture(container)
            actual = crop(thumbnail(screenshot), action.region)
            if actual.size != expected.size:
                raise ValueError(f"invalid checkpoint size for {entry.before}")
            diff = ImageChops.difference(expected, actual)
            # Scale the pixel budget to the region, including small buttons.
            tolerance = 0.002 if isinstance(action, (Finish, AssertVisible)) else 0.004
            if sum(diff.histogram()[25:]) <= tolerance * actual.width * actual.height:
                return screenshot
            if time.monotonic() >= deadline:
                expected.save(artifacts / "expected.png")
                actual.save(artifacts / "actual.png")
                diff.save(artifacts / "diff.png")
                (artifacts / "timeout.png").write_bytes(screenshot)
                reason = action.kind
                if isinstance(action, Finish):
                    reason = action.evidence
                elif isinstance(action, AssertVisible):
                    reason = action.description
                raise RuntimeError(f"Timed out at {entry.before} ({action.region}): {reason}")
            time.sleep(0.20)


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
