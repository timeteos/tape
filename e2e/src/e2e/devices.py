"""Disposable Wayland desktops on an internal Docker bridge."""

import json
import subprocess
import time
from contextlib import ExitStack
from io import BytesIO
from pathlib import Path

from PIL import Image, ImageChops

from .scenario import ROOT, Click, DiskProfile, Keys, NetworkProfile, Scenario, Scroll, TypeText

PROFILES = {
    "slow": ("rate", "2mbit", "delay", "100ms", "loss", "1%"),
    "unreliable": ("delay", "120ms", "90ms", "loss", "8%", "25%", "duplicate", "1%"),
    "partition": ("loss", "100%"),
}


def docker(*args: str, check: bool = True) -> bytes:
    result = subprocess.run(["docker", *args], capture_output=True, timeout=30, check=False)
    if check and result.returncode:
        raise RuntimeError(f"docker {args[0]}: {result.stderr.decode(errors='replace').strip()}")
    return result.stdout


def start_devices(
    resources: ExitStack, scenario: Scenario, binary: Path, fixtures: Path, run_id: str
) -> dict[str, str]:
    network = "none"
    if len(scenario.devices) == 2:
        network = f"tape-e2e-{run_id}"
        docker("network", "create", "--internal", network)
        resources.callback(docker, "network", "rm", network, check=False)

    devices = {}
    for index, device in enumerate(scenario.devices):
        name = f"tape-e2e-{run_id}-{index}"
        tape_args = ["--offline"] if network == "none" else ["tape"]
        mounts = []
        if any(g.device == device and g.disk for g in scenario.goals):
            mounts = ["--tmpfs", "/tmp/tape-media:size=32m,uid=1000,gid=1000,mode=0700"]
        docker(
            "run",
            *mounts,
            "--detach",
            "--rm",
            "--init",
            "--name",
            name,
            "--network",
            network,
            *(["--cap-add", "NET_ADMIN"] if network != "none" else []),
            "--mount",
            f"type=bind,src={binary},dst=/opt/tape/bin/tape,readonly",
            "--mount",
            f"type=bind,src={ROOT / 'assets'},dst=/opt/tape/share/tape/assets,readonly",
            "--mount",
            f"type=bind,src={fixtures},dst=/testdata,readonly",
            "tape-ui-e2e",
            *tape_args,
        )
        resources.callback(docker, "rm", "-f", name, check=False)
        devices[device] = name

    for name in devices.values():
        deadline = time.monotonic() + 15
        while b'"app_id": "com.timo_obrecht.tape"' not in docker(
            "exec", name, "swaymsg", "-t", "get_tree", check=False
        ):
            if time.monotonic() >= deadline:
                raise RuntimeError(f"Tape window did not appear in {name}")
            time.sleep(0.2)
    return devices


def input_action(container: str, action: Click | Scroll | Keys | TypeText) -> None:
    def move(pointer: Click | Scroll) -> str:
        return f"seat seat0 cursor set {pointer.x * 1280 // 1000} {pointer.y * 800 // 1000}"

    match action:
        case Click(button=button):
            code = 1 if button == "left" else 3
            result = docker(
                "exec",
                container,
                "swaymsg",
                "-r",
                f"{move(action)}; seat seat0 cursor press button{code}; "
                f"seat seat0 cursor release button{code}",
            )
            if not all(reply["success"] for reply in json.loads(result)):
                raise RuntimeError("Sway could not deliver the click")
        case Scroll(dy=dy):
            docker("exec", container, "swaymsg", move(action))
            docker("exec", container, "wlrctl", "pointer", "scroll", str(dy), "0")
        case Keys(key=key, modifiers=modifiers):
            flags = [flag for modifier in modifiers for flag in ("-M", modifier)]
            docker("exec", container, "wtype", "-s", "150", *flags, "-k", key)
        case TypeText(text=text):
            docker("exec", container, "wtype", "-s", "150", "--", text)


def capture(container: str) -> bytes:
    return docker("exec", container, "grim", "-o", "HEADLESS-1", "-")


def thumbnail(screenshot: bytes) -> Image.Image:
    with Image.open(BytesIO(screenshot)) as image:
        return image.convert("L").resize((320, 200))


def measure_screen(
    container: str,
    before: bytes,
    started: float,
) -> tuple[bytes, float | None, float | None, float]:
    baseline = thumbnail(before)
    first_change = None
    stable_at = None
    capture_ms = 0.0
    deadline = time.monotonic() + 2.0
    while True:
        capture_started = time.monotonic()
        screenshot = capture(container)
        now = time.monotonic()
        capture_ms += (now - capture_started) * 1000
        frame = thumbnail(screenshot)
        changed = sum(ImageChops.difference(baseline, frame).histogram()[17:]) >= 12
        if changed:
            if first_change is None:
                first_change = now
            stable_at = now
            baseline = frame
        elif stable_at is not None and now - stable_at >= 0.25:
            return (
                screenshot,
                (first_change - started) * 1000 if first_change else None,
                (now - started) * 1000,
                capture_ms,
            )
        if now >= deadline:
            return (
                screenshot,
                (first_change - started) * 1000 if first_change else None,
                None,
                capture_ms,
            )
        time.sleep(0.10)


def set_network(devices: dict[str, str], profile: NetworkProfile) -> None:
    qdisc = ("del", "dev", "eth0", "root")
    if profile != "normal":
        qdisc = ("replace", "dev", "eth0", "root", "netem", *PROFILES[profile])
    for name in devices.values():
        docker("exec", "-u", "0", name, "tc", "qdisc", *qdisc)


def set_disk(container: str, profile: DiskProfile) -> None:
    # Never fill the container root or the host. Require our exact tmpfs mount,
    # verify Tape's pointer, bound the write and confirm ENOSPC via statfs.
    docker(
        "exec",
        container,
        "sh",
        "-ec",
        """
        cd /tmp/tape-media
        grep -q ' /tmp/tape-media tmpfs ' /proc/mounts
        test "$(cat "$HOME/.local/share/tape/files-dir")" = "$PWD"
        rm -f .e2e-padding
        if [ "$1" = full ]; then
            dd if=/dev/zero of=.e2e-padding bs=64K count=512 status=none || :
            test "$(stat -f -c %a .)" = 0
        else
            test "$(stat -f -c %a .)" -gt 0
        fi
    """,
        "disk",
        profile,
    )
