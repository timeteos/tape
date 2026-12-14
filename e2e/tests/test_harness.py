import json
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import httpx
from pydantic import ValidationError

from e2e.cli import resolve_fixtures
from e2e.cli import test as replay_suite
from e2e.model import decide
from e2e.replay import Replay
from e2e.runner import run
from e2e.scenario import ACTION, E2E, ROOT, Click, Finish, Goal, Scenario, load_scenario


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
        self.assertEqual(resolved, (ROOT / "testdata").resolve())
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
        def respond(request: httpx.Request):
            content = json.loads(request.content)["messages"][0]["content"]
            self.assertEqual(len(content), 4)
            self.assertIn("device b", content[2]["text"])
            message = 'List action:\n```json\n{"action":{"kind":"click","button":"right","x":90,"y":100}}\n```'
            return httpx.Response(200, json={"choices": [{"message": {"content": message}}]})

        with httpx.Client(transport=httpx.MockTransport(respond)) as client:
            action = decide(
                client,
                "test",
                self.goal,
                "a",
                b"live",
                ("b", b"reference"),
                [],
                ["a", "b"],
                "normal",
                True,
            )
        self.assertEqual(action, Click(kind="click", button="right", x=90, y=100))
        for bad in [
            {"kind": "click", "x": 1000, "y": 0},
            {"kind": "wait", "seconds": 600},
            {"kind": "key", "key": "a; exit"},
            {"kind": "done", "evidence": ""},
        ]:
            with self.assertRaises(ValidationError):
                ACTION.validate_python(bad)

    def test_bug_then_failure_keeps_evidence_and_cleans_up(self):
        self.enterContext(patch("e2e.runner.E2E", self.root))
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
                    Finish(kind="report_bug", evidence="Unexpected blank screen"),
                    Finish(kind="fail", evidence="Cannot proceed"),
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
            "action": {"kind": "done", "evidence": "Created"},
        }
        self.path.write_text(json.dumps(event))
        replay = Replay(self.path)
        with self.assertRaises(ValueError):
            replay.next(self.goal, "b")
        with self.assertRaises(ValueError):
            replay.checkpoint("a", "../outside.png", b"")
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
                    "action": {"kind": "click", "x": 90, "y": 100},
                }
            )
        )
        with self.assertRaisesRegex(ValueError, "network mismatch"):
            Replay(self.path).prepare(self.goal, "a", {"a": "desktop"}, b"", None, "normal")
