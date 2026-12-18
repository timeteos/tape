import argparse
import os
import shutil
import subprocess
import tempfile
from pathlib import Path
from zipfile import BadZipFile, ZipFile

import yaml
from dotenv import load_dotenv

from .model import DEFAULT_MODEL
from .replay import Replay
from .runner import run
from .scenario import E2E, ROOT, FixtureSource, Scenario, load_scenario


def add_inputs(parser: argparse.ArgumentParser) -> None:
    parser.add_argument(
        "--binary",
        type=Path,
        default=Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")) / "debug/tape",
    )
    parser.add_argument("--fixtures", type=Path)


def binary_input(parser: argparse.ArgumentParser, args: argparse.Namespace) -> Path:
    if not args.binary.is_file():
        parser.error("check --binary (see README)")
    return args.binary.resolve()


def resolve_fixtures(
    source: FixtureSource,
    override: Path | None,
    cache: dict[FixtureSource, Path],
) -> Path:
    if override is not None:
        resolved = override.resolve()
        if not resolved.is_dir():
            raise ValueError("check --fixtures (see README)")
        return resolved
    if source in cache:
        return cache[source]
    if source == "testdata":
        testdata = ROOT / "testdata"
        if not testdata.is_dir():
            raise ValueError(f"missing {source} fixtures directory: {testdata}")
        (E2E / "artifacts").mkdir(exist_ok=True)
        resolved = Path(tempfile.mkdtemp(prefix="testdata-", dir=E2E / "artifacts")) / "testdata"
        shutil.copytree(testdata, resolved)
    else:
        directory = subprocess.check_output([E2E / "fixtures.sh"], text=True).strip()
        resolved = (E2E / directory).resolve()
    if not resolved.is_dir():
        raise ValueError(f"missing {source} fixtures directory: {resolved}")
    pin_mtimes(resolved)
    cache[source] = resolved
    return resolved


FIXTURE_MTIME = 978350400  # 2001-01-01 12:00 UTC


def pin_mtimes(directory: Path) -> None:
    """The file chooser shows modification times relative to today, so a fixture
    checked out or generated on another day would change the recorded screens."""
    for path in [*directory.rglob("*"), directory]:
        os.utime(path, (FIXTURE_MTIME, FIXTURE_MTIME), follow_symlinks=False)


def test() -> None:
    """This entry point never loads credentials or falls back to live actions."""
    parser = argparse.ArgumentParser(description="Replay Tape recordings without a model")
    parser.add_argument("recordings", type=Path, nargs="*")
    add_inputs(parser)
    args = parser.parse_args()
    paths = args.recordings or sorted((E2E / "recordings").glob("*.zip"))
    if not paths:
        parser.error("no recordings found, run e2e with a scenario first")
    binary = binary_input(parser, args)
    if args.fixtures is not None and not args.fixtures.is_dir():
        parser.error("check --fixtures (see README)")
    fixture_cache: dict[FixtureSource, Path] = {}
    failures = 0
    for path in paths:
        try:
            with ZipFile(path) as archive:
                scenario = Scenario.model_validate_json(archive.read("scenario.json"))
                fixtures = resolve_fixtures(scenario.fixtures, args.fixtures, fixture_cache)
                replay = Replay(path, archive)
                if run(path, scenario, binary, fixtures, "", "", replay):
                    continue
        except (
            BadZipFile,
            KeyError,
            ValueError,
            RuntimeError,
            OSError,
            subprocess.SubprocessError,
        ) as error:
            print(f"{path}: {error}", flush=True)
        failures += 1
    print(f"{len(paths) - failures}/{len(paths)} recordings passed")
    raise SystemExit(int(bool(failures)))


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
    add_inputs(parser)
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
    binary = binary_input(parser, args)
    if args.fixtures is not None and not args.fixtures.is_dir():
        parser.error("check --fixtures (see README)")
    fixture_cache: dict[FixtureSource, Path] = {}
    scenario_fixtures: dict[Path, Path] = {}
    for path, scenario in scenarios:
        try:
            fixtures = resolve_fixtures(scenario.fixtures, args.fixtures, fixture_cache)
        except (ValueError, subprocess.SubprocessError) as error:
            parser.error(str(error))
        scenario_fixtures[path] = fixtures
        for goal in scenario.goals:
            if goal.fixture and not (fixtures / goal.fixture).is_dir():
                hint = (
                    "check repo testdata/"
                    if scenario.fixtures == "testdata"
                    else "run ./fixtures.sh"
                )
                parser.error(f"{path} requires {goal.fixture} under --fixtures ({hint})")
    api_key = ""
    if not replay:
        load_dotenv(E2E / ".env")
        api_key = os.environ.get("OPENROUTER_API_KEY", "")
        if not api_key:
            parser.error("set OPENROUTER_API_KEY or use --check or --replay")
    passed = True
    for path, scenario in scenarios:
        fixtures = scenario_fixtures[path]
        for model in args.model or [DEFAULT_MODEL]:
            try:
                if not run(
                    path,
                    scenario,
                    binary,
                    fixtures,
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
            ) as error:
                print(f"{path}: {error}", flush=True)
                passed = False
    raise SystemExit(0 if passed else 1)
