#!/usr/bin/env python3
"""Check every Kotlin external function against each packaged Rust library."""
import argparse
import re
import subprocess
from pathlib import Path


def mangle(name):
    result = ""
    for char in name:
        if char == "_":
            result += "_1"
        elif char in ". /":
            result += "_"
        elif char.isascii() and char.isalnum():
            result += char
        else:
            for offset in range(0, len(encoded := char.encode("utf-16-be")), 2):
                result += f"_0{int.from_bytes(encoded[offset:offset + 2], 'big'):04x}"
    return result


def declarations(root):
    result = {}
    for source in root.rglob("*.kt"):
        if "src/main" not in source.as_posix() or "build" in source.parts:
            continue
        text = re.sub(r"/\*.*?\*/|//[^\n]*", "", source.read_text(), flags=re.S)
        package = re.search(r"^package\s+([\w.]+)", text, re.M)
        if not package:
            continue
        # These modules use named top-level Kotlin classes/objects. Fail on
        # unsupported shapes rather than silently skipping an external.
        owners = list(re.finditer(r"\b(?:class|object)\s+(\w+)", text))
        for method in re.finditer(r"\bexternal\s+fun\s+(\w+)\s*\(", text):
            owner = next((entry[1] for entry in reversed(owners) if entry.start() < method.start()), None)
            if owner is None:
                raise ValueError(f"external without a named owner: {source}")
            symbol = f"Java_{mangle(package[1] + '.' + owner)}_{mangle(method[1])}"
            if symbol in result:
                raise ValueError(f"overloaded external needs an explicit JNI signature: {symbol}")
            result[symbol] = f"{source}: {owner}.{method[1]}"
    if not result:
        raise ValueError("no Kotlin externals found")
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--sources", type=Path, action="append", required=True)
    parser.add_argument("--nm", required=True)
    parser.add_argument("libraries", nargs="+", type=Path)
    args = parser.parse_args()
    expected = {}
    for root in args.sources:
        for symbol, source in declarations(root).items():
            if symbol in expected:
                raise ValueError(f"duplicate JNI declaration: {symbol}")
            expected[symbol] = source
    for library in args.libraries:
        output = subprocess.check_output([args.nm, "-D", "--defined-only", str(library)], text=True)
        exported = {line.split()[-1] for line in output.splitlines() if line.split()}
        missing = {symbol: source for symbol, source in expected.items() if symbol not in exported}
        if missing:
            raise SystemExit("Missing JNI exports in " + str(library) + ":\n" + "\n".join(f"{symbol}: {source}" for symbol, source in missing.items()))
        print(f"JNI exports verified: {len(expected)} Kotlin externals in {library}")


if __name__ == "__main__":
    main()
