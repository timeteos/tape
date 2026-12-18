import json
import shutil
import tempfile
import unittest
from io import BytesIO
from pathlib import Path
from unittest.mock import patch
from zipfile import ZipFile

from PIL import Image
from pydantic import ValidationError
from pydantic_ai.messages import ModelResponse, TextPart, UserPromptPart
from pydantic_ai.models.function import FunctionModel

from e2e.cli import FIXTURE_MTIME, resolve_fixtures
from e2e.cli import test as replay_suite
from e2e.model import DEFAULT_MODEL, decide, make_agent
from e2e.replay import Replay, save_recording
from e2e.runner import run
from e2e.scenario import E2E, ROOT, Click, Decision, Finish, Goal, Region, Scenario, load_scenario

REGION = Region(left=0, top=0, right=500, bottom=500)


class HarnessTest(unittest.TestCase):
    def setUp(self):
        self.root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.path = self.root / "example.yaml"
        self.goal = Goal(device="a", task="Create a library")
        self.scenario = Scenario(devices=["a"], goals=[self.goal])

    def test_offline_suite_fails_closed_for_empty_or_corrupt_recordings(self):
        self.enterContext(patch("e2e.cli.E2E", self.root))
        self.enterContext(patch("e2e.cli.run", side_effect=AssertionError))
        self.enterContext(patch("e2e.cli.load_dotenv", side_effect=AssertionError))
        args = ["e2e-test", "--binary", __file__, "--fixtures", str(self.root)]
        self.enterContext(patch("sys.argv", args))
        with self.assertRaises(SystemExit) as result:
            replay_suite()
        self.assertEqual(result.exception.code, 2)
        (self.root / "recordings").mkdir()
        (self.root / "recordings" / "broken.zip").write_bytes(b"broken")
        with self.assertRaises(SystemExit) as result:
            replay_suite()
        self.assertEqual(result.exception.code, 1)

    def test_all_scenarios_expand(self):
        for path in (E2E / "scenarios").glob("*.yaml"):
            with self.subTest(path=path):
                self.assertTrue(load_scenario(path).goals)

    def test_testdata_fixture_source_and_nested_subpaths(self):
        self.path.write_text(
            "devices: [a]\nfixtures: testdata\ngoals:\n  - device: a\n    fixture: tags/lendemain\n    task: Import\n"
        )
        scenario = load_scenario(self.path)
        self.assertEqual(scenario.fixtures, "testdata")
        self.assertEqual(scenario.goals[0].fixture, "tags/lendemain")
        with patch("e2e.cli.subprocess.check_output", side_effect=AssertionError):
            resolved = resolve_fixtures("testdata", None, {})
        self.assertEqual(resolved.name, "testdata")
        self.assertTrue((resolved / "tags").is_dir())
        self.assertEqual({p.stat().st_mtime for p in [resolved, *resolved.rglob("*")]}, {FIXTURE_MTIME})
        shutil.rmtree(resolved.parent)
        self.path.write_text(
            "devices: [a]\nfixtures: testdata\ngoals:\n  - device: a\n    fixture: ../outside\n    task: Bad\n"
        )
        with self.assertRaises(ValueError):
            load_scenario(self.path)

    def test_invalid_steps_are_rejected_before_launch(self):
        (self.root / "steps.yml").write_text("pair: {device: b, task: Join}")
        for step in [
            "missing",
            "pair",
            "{device: a, network: slow, task: Wait}",
            "{device: a, task: Click, extra: true}",
        ]:
            self.path.write_text(f"devices: [a]\ngoals: [{step}]")
            with self.assertRaises(ValueError):
                load_scenario(self.path)

    def test_model_input_and_action_validation(self):
        attempts = []

        def respond(messages, info):
            attempts.append(messages)
            prompt = messages[0].parts[0]
            self.assertIsInstance(prompt, UserPromptPart)
            content = prompt.content
            self.assertEqual(len(content), 4)
            self.assertEqual(content[1].data, b"live")
            self.assertIn("device b", content[2])
            self.assertEqual(content[3].data, b"reference")
            # A region missing the click must trigger a correction before execution.
            action = {
                "kind": "click",
                "button": "right",
                "x": 900 if len(attempts) == 1 else 90,
                "y": 100,
                "region": REGION.model_dump(),
            }
            return ModelResponse(parts=[TextPart(json.dumps({"action": action}))])

        agent = make_agent(DEFAULT_MODEL, "test")
        with agent.override(model=FunctionModel(respond)):
            action = decide(
                agent, self.goal, "a", b"live", ("b", b"reference"), [], ["a", "b"], "normal", True
            )
        self.assertEqual(len(attempts), 2)
        self.assertEqual(action, Click(kind="click", button="right", x=90, y=100, region=REGION))
        for bad in [
            {"kind": "click", "x": 1000, "y": 0, "region": REGION},
            {"kind": "wait", "seconds": 600},
            {"kind": "key", "key": "a; exit", "region": REGION},
            {"kind": "done", "evidence": "No region"},
            {"kind": "type", "text": "a", "region": dict(REGION.model_dump(), left=500)},
        ]:
            with self.assertRaises(ValidationError):
                Decision.model_validate({"action": bad})

    def test_waits_are_observations_and_only_the_selected_region_must_match(self):
        def frame(target, player):
            image = Image.new("L", (320, 200), player)
            image.paste(target, (0, 0, 160, 100))
            buf = BytesIO()
            image.save(buf, format="PNG")
            return buf.getvalue()

        trace = self.root / "trace.jsonl"
        events = [
            {"kind": "wait", "seconds": 2},
            {
                "kind": "assert_visible",
                "description": "Tracks loaded",
                "region": REGION.model_dump(),
            },
            {"kind": "done", "evidence": "Tracks loaded", "region": REGION.model_dump()},
        ]
        trace.write_text(
            "".join(
                json.dumps(
                    {
                        "goal": self.goal.task,
                        "from_device": "a",
                        "network": "normal",
                        "before": f"{i}.png",
                        "action": action,
                    }
                )
                + "\n"
                for i, action in enumerate(events)
            )
        )
        for i in [1, 2]:
            (self.root / f"{i}.png").write_bytes(frame(255, 0))
        path = self.root / "run.zip"
        save_recording(path, self.scenario, self.root)
        with ZipFile(path) as archive:
            self.assertNotIn("0.png", archive.namelist())
            for replay in (Replay(trace), Replay(path, archive)):
                self.assertEqual(len(replay.actions), 2)
                self.assertEqual(replay.expected(replay.actions[0]).size, (160, 100))
                ready = frame(255, 150)
                with (
                    patch("e2e.replay.capture", side_effect=[frame(0, 20), frame(0, 80), ready]),
                    patch("e2e.replay.time.sleep") as sleep,
                ):
                    self.assertEqual(replay.checkpoint("a", replay.actions[0], self.root), ready)
                    self.assertEqual(sleep.call_count, 2)
                with (
                    patch("e2e.replay.capture", return_value=frame(0, 0)),
                    patch("e2e.replay.time.monotonic", side_effect=[0, 121]),
                    self.assertRaisesRegex(RuntimeError, "Tracks loaded"),
                ):
                    replay.checkpoint("a", replay.actions[1], self.root)
                for name in ("expected", "actual", "diff", "timeout"):
                    self.assertTrue((self.root / f"{name}.png").is_file())

    def test_bug_then_failure_keeps_evidence_and_cleans_up(self):
        self.enterContext(patch("e2e.runner.E2E", self.root))
        self.enterContext(patch("e2e.runner.make_agent"))
        cleanup = []

        def devices(stack, *args):
            stack.callback(cleanup.append, True)
            return {"a": "test-device"}

        self.enterContext(patch("e2e.runner.start_devices", devices))
        self.enterContext(patch("e2e.runner.capture", return_value=b"frame"))
        self.enterContext(
            patch(
                "e2e.runner.decide",
                side_effect=[
                    Finish(region=REGION, kind="report_bug", evidence="Unexpected blank screen"),
                    Finish(region=REGION, kind="fail", evidence="Cannot proceed"),
                ],
            )
        )
        self.assertFalse(run(self.path, self.scenario, self.root, self.root, "test", ""))
        report = json.loads(next(self.root.glob("artifacts/*/report.json")).read_text())
        self.assertEqual(report["status"], "failed")
        self.assertFalse((self.root / "recordings").exists())
        self.assertEqual(report["bug_reports"][0]["screenshot"], "01-00.png")
        self.assertEqual(len(report["transitions"]), 2)
        self.assertEqual(cleanup, [True])

    def test_replay_rejects_mismatches_and_missing_actions(self):
        event = {
            "goal": self.goal.task,
            "from_device": "a",
            "before": "before.png",
            "screenshot": "after.png",
            "network": "normal",
            "action": {"kind": "done", "evidence": "Created", "region": REGION.model_dump()},
        }
        self.path.write_text(json.dumps(event))
        replay = Replay(self.path)
        with self.assertRaises(ValueError):
            replay.next(self.goal, "b")
        with self.assertRaises(ValueError):
            replay.expected(replay.actions[0].model_copy(update={"before": "../outside.png"}))
        replay.next(self.goal, "a")
        with self.assertRaises(ValueError):
            replay.next(self.goal, "a")

    def test_replay_rejects_a_changed_network_schedule_before_clicking(self):
        self.path.write_text(
            json.dumps(
                {
                    "goal": self.goal.task,
                    "from_device": "a",
                    "network": "partition",
                    "before": "before.png",
                    "screenshot": "after.png",
                    "action": {"kind": "click", "x": 90, "y": 100, "region": REGION.model_dump()},
                }
            )
        )
        with self.assertRaisesRegex(ValueError, "network mismatch"):
            Replay(self.path).prepare(self.goal, "a", {"a": "desktop"}, None, "normal", self.root)
