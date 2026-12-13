import argparse
import os
import subprocess
from pathlib import Path

import httpx
import yaml
from dotenv import load_dotenv

from .model import DEFAULT_MODEL
from .replay import Replay
from .runner import run
from .scenario import E2E, ROOT, load_scenario


def main() -> None:
    parser = argparse.ArgumentParser(description="Run Tape desktop scenarios in Docker")
    parser.add_argument("scenarios", type=Path, nargs="+")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument(
        "--model",
        action="append",
        help=f"OpenRouter vision model (default: {DEFAULT_MODEL})",
    )
    mode.add_argument("--replay", type=Path, help="replay one trace.jsonl without calling a model")
    mode.add_argument("--check", action="store_true", help="validate YAML only")
    parser.add_argument(
        "--binary",
        type=Path,
        default=Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")) / "debug/tape",
    )
    parser.add_argument("--fixtures", type=Path, default=ROOT / "testdata")
    args = parser.parse_args()
    if args.replay and len(args.scenarios) != 1:
        parser.error("--replay requires exactly one scenario")
    try:
        scenarios = [(path, load_scenario(path)) for path in args.scenarios]
        replay = Replay(args.replay.resolve()) if args.replay else None
    except (ValueError, OSError, yaml.YAMLError) as error:
        parser.error(str(error))
    if args.check:
        for path, scenario in scenarios:
            print(f"{path}: {len(scenario.goals)} goals")
        return
    if not args.fixtures.is_dir() or not args.binary.is_file():
        parser.error("check --fixtures and --binary (see README)")
    for path, scenario in scenarios:
        for goal in scenario.goals:
            if goal.fixture and not (args.fixtures / goal.fixture).is_dir():
                parser.error(f"{path} requires {goal.fixture} under --fixtures (run ./fixtures.sh)")
    api_key = ""
    if not replay:
        load_dotenv(E2E / ".env")
        api_key = os.environ.get("OPENROUTER_API_KEY", "")
        if not api_key:
            parser.error("set OPENROUTER_API_KEY or use --check or --replay")
    passed = True
    for path, scenario in scenarios:
        for model in args.model or [DEFAULT_MODEL]:
            try:
                if not run(
                    path,
                    scenario,
                    args.binary.resolve(),
                    args.fixtures.resolve(),
                    model,
                    api_key,
                    replay,
                ):
                    passed = False
            except (
                RuntimeError,
                ValueError,
                OSError,
                subprocess.SubprocessError,
                httpx.HTTPError,
            ) as error:
                print(f"{path}: {error}", flush=True)
                passed = False
    raise SystemExit(0 if passed else 1)
