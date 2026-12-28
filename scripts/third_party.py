"""The licenses of the third-party crates which the distributed packages carry.

The python wheel links the extension (`crates/python`) and embeds the WebAssembly modules,
the npm package ships the modules alone. The crates of each come from `cargo tree` over
`Cargo.lock`, without build dependencies and procedural macros, which generate code at build
time and are not compiled into an artifact, and without the crates of this repository.

    python3 scripts/third_party.py              # print the table
    python3 scripts/third_party.py --write      # write it into README.md
    python3 scripts/third_party.py --check      # fail when README.md differs (CI)

The C libraries, the data and the fonts which are no crates are in the table of the main
dependencies of README.md and in THIRD_PARTY.md.
"""

import argparse
import re
import subprocess
import sys
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
README = ROOT / "README.md"
BEGIN = "<!-- third-party crates: written by scripts/third_party.py, do not edit -->"
END = "<!-- end of the third-party crates -->"

#: the WebAssembly modules, as `crates/host/build.rs` builds them: in the npm package and in
#: the wheel, which embeds them
MODULES = [
    ["-p", "sbmlsim-engine", "--target", "wasm32-wasip1", "--features", "exports"],
    ["-p", "sbmlsim-mathlib", "--target", "wasm32-unknown-unknown"],
    ["-p", "sbmlsim-wasm", "--target", "wasm32-unknown-unknown"],
    ["-p", "sbmlsim-plot-wasm", "--target", "wasm32-wasip1"],
]
#: the extension of the python package, for the wheels of every platform
WHEEL = [["-p", "sbmlsim-python", "--target", "all"]]

LINE = re.compile(
    r"^(?P<name>\S+) v(?P<version>\S+)(?: \((?P<source>[^)]*)\))?\t(?P<license>.*)$"
)


def crates(arguments: list[str]) -> set[tuple[str, str, str]]:
    """The third-party crates of a `cargo tree`: name, version and license."""
    command = [
        "cargo",
        "tree",
        "--locked",
        "-e",
        "normal,no-proc-macro",
        "--prefix",
        "none",
        "--format",
        "{p}\t{l}",
        *arguments,
    ]
    output = subprocess.run(
        command, cwd=ROOT, check=True, capture_output=True, text=True
    ).stdout
    found = set()
    for line in output.splitlines():
        match = LINE.match(line.removesuffix(" (*)"))
        if match is None:
            continue
        source = match["source"] or ""
        # Vendored crates retain their upstream license and distribution notice.
        if Path(source).is_absolute() and not Path(source).is_relative_to(
            ROOT / "third_party"
        ):
            continue
        name = match["name"]
        if source.startswith("http"):
            name = f"{name} (git)"
        found.add((name, match["version"], match["license"] or "unknown"))
    return found


def table() -> str:
    """The markdown table: every license with its crates and the packages which carry them."""
    modules = set().union(*(crates(arguments) for arguments in MODULES))
    wheel = modules | set().union(*(crates(arguments) for arguments in WHEEL))
    by_license: dict[str, dict[str, list[str]]] = defaultdict(lambda: defaultdict(list))
    for name, version, license in sorted(wheel, key=lambda c: (c[0].lower(), c[1])):
        ships = "wheel, npm" if (name, version, license) in modules else "wheel"
        by_license[license][ships].append(f"{name} {version}")
    lines = ["| License | Ships in | Crates |", "| --- | --- | --- |"]
    for license in sorted(
        by_license, key=lambda name: (-sum(map(len, by_license[name].values())), name)
    ):
        for ships in sorted(by_license[license], reverse=True):
            names = ", ".join(by_license[license][ships])
            lines.append(f"| {license} | {ships} | {names} |")
    return "\n".join(lines)


def main() -> int:
    """Prints, writes or checks the table."""
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument(
        "--write", action="store_true", help="write the table into README.md"
    )
    mode.add_argument(
        "--check", action="store_true", help="fail when README.md differs"
    )
    arguments = parser.parse_args()
    generated = table()
    if not (arguments.write or arguments.check):
        print(generated)
        return 0
    text = README.read_text()
    start, stop = text.index(BEGIN) + len(BEGIN), text.index(END)
    written = f"{text[:start]}\n{generated}\n{text[stop:]}"
    if arguments.write:
        README.write_text(written)
        return 0
    if written != text:
        print(
            "README.md: the table of the third-party crates is not the one of Cargo.lock; "
            "run python3 scripts/third_party.py --write",
            file=sys.stderr,
        )
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
