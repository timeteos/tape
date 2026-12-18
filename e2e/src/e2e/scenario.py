from pathlib import Path
from typing import Annotated, Literal, Self, TypedDict

import yaml
from pydantic import BaseModel, ConfigDict, Field, TypeAdapter, field_validator, model_validator

E2E = Path(__file__).resolve().parents[2]
ROOT = E2E.parent


class Spec(BaseModel):
    model_config = ConfigDict(extra="forbid")


class Region(Spec):
    """Normalized bounds, exclusive on the right and bottom."""

    left: int = Field(ge=0, lt=1000)
    top: int = Field(ge=0, lt=1000)
    right: int = Field(gt=0, le=1000)
    bottom: int = Field(gt=0, le=1000)

    @model_validator(mode="after")
    def check_bounds(self) -> Self:
        if self.right <= self.left or self.bottom <= self.top:
            raise ValueError("region must have positive width and height")
        return self


class VisualAction(Spec):
    region: Region


class PointerPosition(VisualAction):
    x: int = Field(ge=0, lt=1000)
    y: int = Field(ge=0, lt=1000)

    @model_validator(mode="after")
    def check_target(self) -> Self:
        r = self.region
        if not (r.left <= self.x < r.right and r.top <= self.y < r.bottom):
            raise ValueError("region must contain the pointer target")
        return self


class Click(PointerPosition):
    button: Literal["left", "right"] = "left"
    kind: Literal["click"]


class Scroll(PointerPosition):
    kind: Literal["scroll"]
    dy: int = Field(ge=-1200, le=1200)


# Names models use for keys, to the XKB keysyms wtype takes.
KEY_NAMES = {
    "esc": "Escape",
    "escape": "Escape",
    "enter": "Return",
    "return": "Return",
    "tab": "Tab",
    "space": "space",
    "backspace": "BackSpace",
    "delete": "Delete",
    "del": "Delete",
    "up": "Up",
    "down": "Down",
    "left": "Left",
    "right": "Right",
    "home": "Home",
    "end": "End",
    "pageup": "Prior",
    "page_up": "Prior",
    "pagedown": "Next",
    "page_down": "Next",
}


class Keys(VisualAction):
    kind: Literal["key"]
    key: str = Field(
        pattern=r"^[a-zA-Z0-9_]+$",
        description="An XKB keysym such as Escape, Return, Tab, BackSpace, Down or a",
    )
    modifiers: list[Literal["ctrl", "shift", "alt", "logo"]] = Field(default_factory=list)

    @field_validator("key")
    @classmethod
    def keysym(cls, key: str) -> str:
        return KEY_NAMES.get(key.lower(), key)


class TypeText(VisualAction):
    kind: Literal["type"]
    text: str


type NetworkProfile = Literal["normal", "slow", "unreliable", "partition"]
type DiskProfile = Literal["full", "normal"]
type FixtureSource = Literal["synthetic", "testdata"]


class Network(VisualAction):
    kind: Literal["network"]
    profile: NetworkProfile


class SwitchDevice(VisualAction):
    kind: Literal["switch_device"]
    device: str


class Wait(Spec):
    kind: Literal["wait"]
    seconds: float = Field(ge=0.25, le=5)


class AssertVisible(VisualAction):
    kind: Literal["assert_visible"]
    description: str = Field(min_length=1)


class Finish(VisualAction):
    kind: Literal["done", "fail", "report_bug"]
    evidence: str = Field(min_length=1)


type Action = Annotated[
    Click | Scroll | Keys | TypeText | Network | SwitchDevice | Wait | AssertVisible | Finish,
    Field(discriminator="kind"),
]


class Decision(Spec):
    action: Action


class TraceEvent(TypedDict):
    action: dict[str, object]
    screenshot: str
    network: str
    model_ms: float
    action_ms: float
    capture_ms: float
    first_visual_change_ms: float | None
    visually_stable_ms: float | None


class Goal(Spec):
    fixture: str | None = Field(default=None, pattern=r"^[a-zA-Z0-9_-]+(?:/[a-zA-Z0-9_-]+)*$")
    device: str
    network: NetworkProfile | None = None
    disk: DiskProfile | None = None
    task: str = Field(min_length=1)


class Scenario(Spec):
    devices: list[str] = Field(min_length=1, max_length=2)
    fixtures: FixtureSource = "synthetic"
    goals: list[Goal] = Field(min_length=1)
    max_steps: int = Field(default=20, ge=1, le=100)

    @model_validator(mode="after")
    def check_references(self) -> Self:
        if len(set(self.devices)) != len(self.devices):
            raise ValueError("device names must be distinct")
        for goal in self.goals:
            if goal.network is not None and len(self.devices) != 2:
                raise ValueError("scheduled network changes require two devices")
            if goal.device not in self.devices:
                raise ValueError(f"unknown goal device {goal.device!r}")
        return self


def load_scenario(path: Path) -> Scenario:
    """Expand named steps before checking device and network references."""
    data = yaml.safe_load(path.read_text())
    if isinstance(data, dict) and isinstance(data.get("goals"), list):
        shared = None
        for index, item in enumerate(data["goals"]):
            if isinstance(item, str):
                if shared is None:
                    shared = TypeAdapter(dict[str, Goal]).validate_python(
                        yaml.safe_load((path.parent / "steps.yml").read_text())
                    )
                if item not in shared:
                    raise ValueError(f"unknown shared step {item!r}")
                data["goals"][index] = shared[item]
    return Scenario.model_validate(data)
