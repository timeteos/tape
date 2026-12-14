"""One disposable set of desktops and one evidence directory per run."""

import json
import re
import subprocess
import tempfile
import time
import uuid
from contextlib import ExitStack
from dataclasses import dataclass, field
from pathlib import Path
from typing import TextIO

import httpx

from .devices import capture, input_action, measure_screen, set_disk, set_network, start_devices
from .model import decide
from .replay import Replay, save_recording
from .scenario import (
    E2E,
    ROOT,
    Action,
    Finish,
    Goal,
    Network,
    NetworkProfile,
    Scenario,
    SwitchDevice,
    TraceEvent,
    Wait,
)


@dataclass
class Session:
    scenario: Scenario
    devices: dict[str, str]
    artifacts: Path
    trace: TextIO
    model: str
    client: httpx.Client | None
    replay: Replay | None
    profile: NetworkProfile = "normal"
    events: list[dict] = field(default_factory=list)
    disk_events: list[dict] = field(default_factory=list)
    bugs: list[dict] = field(default_factory=list)
    transitions: list[dict] = field(default_factory=list)

    def network(self, index: int, profile: NetworkProfile) -> None:
        if profile == self.profile:
            return
        set_network(self.devices, profile)
        self.profile = profile
        self.events.append({"goal": index, "profile": profile, "time": time.time()})

    def perform(
        self,
        index: int,
        device: str,
        screen: bytes,
        action: Action,
        scripted: bool,
        image: str,
        model_ms: float,
    ) -> tuple[str, bytes, TraceEvent]:
        started = time.monotonic()
        container = self.devices[device]
        first_ms = stable_ms = None
        match action:
            case SwitchDevice():
                if action.device not in self.devices or action.device == device:
                    raise ValueError(f"cannot switch to {action.device!r} from {device!r}")
                device = action.device
            case Network():
                if scripted or len(self.devices) != 2:
                    raise ValueError("network actions need two devices without scheduled profiles")
                self.network(index, action.profile)
            case Wait():
                time.sleep(action.seconds)
            case Finish():
                pass
            case _:
                input_action(container, action)
        action_ms = (time.monotonic() - started) * 1000
        if isinstance(action, (Finish, SwitchDevice, Wait)):
            capture_started = time.monotonic()
            screen = capture(self.devices[device])
            capture_ms = (time.monotonic() - capture_started) * 1000
        else:
            screen, first_ms, stable_ms, capture_ms = measure_screen(container, screen, started)
        event: TraceEvent = {
            "action": action.model_dump(),
            "screenshot": image,
            "network": self.profile,
            "model_ms": round(model_ms, 1),
            "action_ms": round(action_ms, 1),
            "capture_ms": round(capture_ms, 1),
            "first_visual_change_ms": round(first_ms, 1) if first_ms is not None else None,
            "visually_stable_ms": round(stable_ms, 1) if stable_ms is not None else None,
        }
        return device, screen, event

    def goal(self, index: int, goal: Goal) -> None:
        if goal.network is not None:
            self.network(index, goal.network)
        if goal.disk is not None:
            set_disk(self.devices[goal.device], goal.disk)
            self.disk_events.append({"goal": index, "device": goal.device, "profile": goal.disk})
        scripted = any(g.network is not None for g in self.scenario.goals)
        device = goal.device
        history: list[TraceEvent] = []
        other: tuple[str, bytes] | None = None
        screen = capture(self.devices[device])
        image = f"{index:02}-00.png"
        (self.artifacts / image).write_bytes(screen)
        for step in range(1, self.scenario.max_steps + 1):
            container = self.devices[device]
            model_ms = 0.0
            recorded = None
            if self.replay:
                recorded, screen = self.replay.prepare(
                    goal, device, self.devices, screen, other, self.profile
                )
                action = recorded.action
                (self.artifacts / image).write_bytes(screen)
            else:
                assert self.client is not None
                started = time.monotonic()
                action = decide(
                    self.client,
                    self.model,
                    goal,
                    device,
                    screen,
                    other,
                    history,
                    self.scenario.devices,
                    self.profile,
                    scripted,
                )
                model_ms = (time.monotonic() - started) * 1000

            before, source = image, device
            if isinstance(action, SwitchDevice):
                other = (device, screen)
            image = f"{index:02}-{step:02}.png"
            device, screen, event = self.perform(
                index, device, screen, action, scripted, image, model_ms
            )
            (self.artifacts / image).write_bytes(screen)
            if self.replay and recorded and isinstance(action, Finish) and action.kind == "done":
                screen = self.replay.checkpoint(container, recorded.screenshot, screen)
                (self.artifacts / image).write_bytes(screen)

            history.append(event)
            record = {
                "goal": goal.task,
                "device": device,
                "from_device": source,
                "before": before,
                **event,
            }
            self.transitions.append(record)
            self.trace.write(json.dumps(record) + "\n")
            self.trace.flush()
            print(f"{index}.{step} {source}: {action.kind}", flush=True)
            if isinstance(action, Finish):
                if action.kind == "done":
                    return
                if action.kind == "fail":
                    raise GoalFailed(action.evidence)
                self.bugs.append(
                    {
                        "goal": goal.task,
                        "device": device,
                        "evidence": action.evidence,
                        "screenshot": before,
                        "transition": len(self.transitions),
                    }
                )
        raise GoalFailed(f"goal {index} exceeded its {self.scenario.max_steps}-action limit")


class GoalFailed(Exception):
    pass


def run(
    path: Path,
    scenario: Scenario,
    binary: Path,
    fixtures: Path,
    model: str,
    api_key: str,
    replay: Replay | None = None,
) -> bool:
    root = E2E / "artifacts"
    root.mkdir(exist_ok=True)
    artifacts = Path(tempfile.mkdtemp(prefix=f"{path.stem}-", dir=root))
    print(f"{path} ({'replay' if replay else model}): {artifacts}", flush=True)
    report: dict[str, object] = {
        "scenario": str(path),
        "commit": subprocess.check_output(
            ["git", "-C", str(ROOT), "rev-parse", "HEAD"], text=True
        ).strip(),
        "binary": str(binary),
        "model": None if replay else model,
        "replay_of": str(replay.path) if replay else None,
        "status": "incomplete",
    }
    try:
        with ExitStack() as resources, (artifacts / "trace.jsonl").open("w") as trace:
            client = (
                None
                if replay
                else resources.enter_context(
                    httpx.Client(headers={"Authorization": f"Bearer {api_key}"})
                )
            )
            devices = start_devices(resources, scenario, binary, fixtures, uuid.uuid4().hex[:12])
            session = Session(scenario, devices, artifacts, trace, model, client, replay)
            report.update(
                transitions=session.transitions,
                network_events=session.events,
                disk_events=session.disk_events,
                bug_reports=session.bugs,
            )
            for index, goal in enumerate(scenario.goals, 1):
                session.goal(index, goal)
            if replay and replay.index != len(replay.actions):
                raise ValueError("the recorded trace contains unused actions")
        if not replay and not session.bugs:
            model_name = re.sub(r"[^a-zA-Z0-9._-]+", "-", model)
            target = E2E / "recordings" / f"{path.stem}-{model_name}.zip"
            save_recording(target, scenario, artifacts)
            print(f"Recorded {target}", flush=True)
        report["status"] = "passed"
        return True
    except GoalFailed as error:
        print(f"Failed: {error}", flush=True)
        report.update(status="failed", failure=str(error))
        return False
    except Exception as error:
        report.update(status="error", error=str(error))
        raise
    finally:
        (artifacts / "report.json").write_text(json.dumps(report, indent=2) + "\n")
