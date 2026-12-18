"""Small opt-in check of real input, capture, network shaping and offline replay."""

import os
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from e2e.cli import test as replay_suite
from e2e.runner import run
from e2e.scenario import (
    ROOT,
    Click,
    Finish,
    Goal,
    Region,
    Scenario,
    SwitchDevice,
    TypeText,
    Wait,
)


@unittest.skipUnless(os.getenv("TAPE_DOCKER_TEST"), "requires the Tape binary and Docker image")
class DesktopTest(unittest.TestCase):
    def test_record_and_replay(self):
        binary = Path(os.environ.get("BIN", ROOT / "target/debug/tape")).resolve()
        scenario = Scenario(
            devices=["a", "b"],
            goals=[
                Goal(device="a", task="Create Probe Library"),
                Goal(device="b", network="slow", task="Check B starts independently"),
                Goal(
                    device="a",
                    network="partition",
                    disk="full",
                    task="Check the library remains accessible",
                ),
                Goal(device="a", network="unreliable", task="Check loss and jitter"),
                Goal(device="a", network="normal", disk="normal", task="Return to normal"),
            ],
        )
        dialog = Region(left=290, top=360, right=710, bottom=660)
        library = Region(left=0, top=0, right=810, bottom=690)
        done = Finish(region=library, kind="done", evidence="Verified on screen")
        actions = iter(
            [
                Wait(kind="wait", seconds=1),
                Click(region=dialog, kind="click", x=400, y=560),
                TypeText(region=dialog, kind="type", text="Probe Library"),
                Click(region=dialog, kind="click", x=642, y=569),
                Wait(kind="wait", seconds=1),
                done,
                done,
                SwitchDevice(region=library, kind="switch_device", device="b"),
                SwitchDevice(region=library, kind="switch_device", device="a"),
                done,
                done,
                done,
            ]
        )

        def driver(agent, goal, device, screen, *args):
            action = next(actions)
            if action == done:
                # The driver is scripted, so independently check the window before accepting.
                text = subprocess.check_output(
                    [
                        "docker",
                        "run",
                        "--rm",
                        "--network",
                        "none",
                        "-i",
                        "--entrypoint",
                        "tesseract",
                        "tape-ui-e2e",
                        "stdin",
                        "stdout",
                        "--psm",
                        "11",
                    ],
                    input=screen,
                ).decode()
                self.assertIn("Create library" if device == "b" else "Your library is empty", text)
            return action

        directory = Path(self.enterContext(tempfile.TemporaryDirectory()))
        fixtures = directory / "fixtures"
        fixtures.mkdir()
        self.enterContext(patch("e2e.runner.E2E", directory))
        self.enterContext(patch("e2e.cli.E2E", directory))
        with (
            patch("e2e.runner.decide", side_effect=driver),
            patch("e2e.runner.make_agent"),
        ):
            self.assertTrue(
                run(
                    Path("desktop-test"),
                    scenario,
                    binary,
                    fixtures,
                    "scripted",
                    "",
                )
            )
            recording = directory / "recordings" / "desktop-test-scripted.zip"
            self.assertTrue(recording.is_file())
            args = ["e2e-test", "--binary", str(binary), "--fixtures", str(fixtures)]
            with (
                patch("sys.argv", args),
                patch("e2e.cli.load_dotenv", side_effect=AssertionError),
                patch("e2e.runner.decide", side_effect=AssertionError),
                patch("e2e.runner.make_agent", side_effect=AssertionError),
                self.assertRaises(SystemExit) as result,
            ):
                replay_suite()
            self.assertEqual(result.exception.code, 0)
            self.assertEqual(list(recording.parent.iterdir()), [recording])
