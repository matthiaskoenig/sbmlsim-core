"""What a measurement of the documentation was made with, recorded by the measurement itself.

The pages [Benchmarks](../docs/benchmarks.md) and [Test suite](../docs/testsuite.md) show
results of a build of sbmlsim-core, and each starts with the version, the commit, the date and
the machine of that build and run. Those are never typed: the script which runs the measurement
(`scripts/bench_hosts.py`, `scripts/testsuite_data.py`) records them with `record` into the data
file of the page (`bench/hosts.json`, `docs/data/testsuite.json`), and the script which renders
the page reads them back with `require`, which refuses a data file without them.

- **The version** is what the measured command line prints for `--version`, the binary itself.
- **The commit** is the one of the checkout the binary was built from (`--tree`), which must
  carry the version of the binary in its `Cargo.toml` and have no local changes; a tag which
  names the commit is kept, so a page can link the release.
- **The load** is `/proc/loadavg`, sampled every 30 s for the whole run (`LoadLog`), with the
  output of `uptime` before and after: a run on a loaded machine is visible in its data.
"""

from __future__ import annotations

import datetime
import os
import platform
import re
import subprocess
import threading
import time
import tomllib
from collections.abc import Mapping
from pathlib import Path
from types import TracebackType
from typing import Any

#: The repository the commits and tags of a page link to.
REPOSITORY: str = "https://github.com/matthiaskoenig/sbmlsim-core"

#: The fields every record has, which `require` checks.
REQUIRED: tuple[str, ...] = (
    "sbmlsim_core_version",
    "commit",
    "date",
    "host",
    "load",
)


def cli_version(cli: Path) -> str:
    """The version a command line of sbmlsim-core reports for itself.

    Args:
        cli: The binary.

    Returns:
        The version, e.g. `0.87.0`.

    Raises:
        SystemExit: The binary does not report a version of sbmlsim-core.
    """
    out = subprocess.run(
        [str(cli), "--version"], check=True, capture_output=True, text=True
    ).stdout.strip()
    match = re.fullmatch(r"sbmlsim-core (\d+\.\d+\.\d+\S*)", out)
    if match is None:
        raise SystemExit(f"{cli} --version printed {out!r}, not a sbmlsim-core version")
    return match.group(1)


def _git(tree: Path, *args: str) -> str:
    return subprocess.run(
        ["git", "-C", str(tree), *args], check=True, capture_output=True, text=True
    ).stdout.strip()


def tree_version(tree: Path) -> str:
    """The version of the workspace of a checkout.

    Args:
        tree: The checkout.

    Returns:
        `version` of `[workspace.package]` of its `Cargo.toml`.
    """
    manifest = tomllib.loads((tree / "Cargo.toml").read_text(encoding="utf-8"))
    return manifest["workspace"]["package"]["version"]


def build_of(cli: Path, tree: Path, *, allow_dirty: bool = False) -> dict[str, Any]:
    """The version and the commit of a command line and the checkout it was built from.

    Args:
        cli: The binary.
        tree: The checkout it was built from.
        allow_dirty: Accept a checkout with local changes, which the record then says.

    Returns:
        `sbmlsim_core_version`, `commit`, `tag` (`None` without one) and `dirty`.

    Raises:
        SystemExit: The binary and the checkout differ in their version, or the checkout has
            local changes without `allow_dirty`.
    """
    version = cli_version(cli)
    if version != tree_version(tree):
        raise SystemExit(
            f"{cli} is sbmlsim-core {version}, but {tree} is {tree_version(tree)}: "
            "--tree must be the checkout the binary was built from"
        )
    dirty = bool(_git(tree, "status", "--porcelain", "--untracked-files=no"))
    if dirty and not allow_dirty:
        raise SystemExit(f"{tree} has local changes; commit them or pass --allow-dirty")
    tags = _git(tree, "tag", "--points-at", "HEAD", "--list", "v*").split()
    return {
        "sbmlsim_core_version": version,
        "commit": _git(tree, "rev-parse", "HEAD"),
        "tag": f"v{version}" if f"v{version}" in tags else None,
        "dirty": dirty,
    }


def host() -> dict[str, Any]:
    """The machine a measurement runs on.

    Returns:
        `cpu` (the model name of the processor), `cores` (logical), `os` and `kernel`.
    """
    cpu = platform.processor() or platform.machine()
    cpuinfo = Path("/proc/cpuinfo")
    if cpuinfo.exists():
        for line in cpuinfo.read_text().splitlines():
            if line.startswith("model name"):
                cpu = line.split(":", 1)[1].strip()
                break
    system = platform.system()
    os_release = Path("/etc/os-release")
    if os_release.exists():
        fields = dict(
            line.split("=", 1)
            for line in os_release.read_text().splitlines()
            if "=" in line
        )
        system = fields.get("PRETTY_NAME", system).strip('"')
    return {
        "cpu": re.sub(r"\s+", " ", cpu),
        "cores": os.cpu_count(),
        "os": system,
        "kernel": f"{platform.system()} {platform.release()}",
    }


def uptime() -> str:
    """The output of `uptime`, the load of the machine at a moment.

    Returns:
        The line, stripped.
    """
    return subprocess.run(
        ["uptime"], check=True, capture_output=True, text=True
    ).stdout.strip()


def loadavg() -> tuple[float, float, float]:
    """The load averages of the machine.

    Returns:
        The averages over 1, 5 and 15 minutes.
    """
    one, five, fifteen = Path("/proc/loadavg").read_text().split()[:3]
    return float(one), float(five), float(fifteen)


class LoadLog:
    """The load of the machine during a run, sampled in a thread.

    Use it as a context manager around the run; `summary` is the record of the load.

    Attributes:
        interval: The seconds between two samples.
        samples: `[seconds since the start, 1, 5, 15 minute load average]` per sample.
        before: `uptime` when the run started.
        after: `uptime` when it ended.
    """

    def __init__(self, interval: float = 30.0) -> None:
        """Make the log.

        Args:
            interval: The seconds between two samples.
        """
        self.interval = interval
        self.samples: list[list[float]] = []
        self.before = ""
        self.after = ""
        self._stop = threading.Event()
        self._thread = threading.Thread(target=self._run, daemon=True)
        self._start = 0.0

    def _sample(self) -> None:
        self.samples.append([round(time.monotonic() - self._start, 1), *loadavg()])

    def _run(self) -> None:
        while not self._stop.wait(self.interval):
            self._sample()

    def __enter__(self) -> LoadLog:
        """Start sampling."""
        self.before = uptime()
        self._start = time.monotonic()
        self._sample()
        self._thread.start()
        return self

    def __exit__(
        self,
        kind: type[BaseException] | None,
        value: BaseException | None,
        traceback: TracebackType | None,
    ) -> None:
        """Stop sampling."""
        self._stop.set()
        self._thread.join()
        self._sample()
        self.after = uptime()

    def summary(self) -> dict[str, Any]:
        """The record of the load.

        Returns:
            `before` and `after` (`uptime`), the range of the 1 minute load average
            (`min_1m`, `max_1m`), the interval and the samples.
        """
        ones = [s[1] for s in self.samples]
        return {
            "before": self.before,
            "after": self.after,
            "min_1m": min(ones),
            "max_1m": max(ones),
            "interval_s": self.interval,
            "samples": self.samples,
        }


def record(
    build: Mapping[str, Any], load: LoadLog, started: datetime.datetime
) -> dict[str, Any]:
    """The record of a measurement.

    Args:
        build: The version and the commit (`build_of`).
        load: The load of the run, ended.
        started: When the run started.

    Returns:
        The record, with every field of `REQUIRED`.
    """
    return {
        **build,
        "date": started.astimezone(datetime.UTC).isoformat(timespec="seconds"),
        "host": host(),
        "load": load.summary(),
    }


def now() -> datetime.datetime:
    """The time a run starts at, in UTC.

    Returns:
        The current time.
    """
    return datetime.datetime.now(datetime.UTC)


def require(record: Mapping[str, Any] | None, source: str) -> Mapping[str, Any]:
    """Check that a data file says what produced it.

    Args:
        record: The record of the data file, `None` where it has none.
        source: The data file, for the message.

    Returns:
        The record.

    Raises:
        ValueError: The record or one of its fields is missing.
    """
    if not isinstance(record, Mapping):
        raise ValueError(
            f"{source} does not record the build which produced it (`measured`); "
            "measure again with the script of the page"
        )
    missing = [key for key in REQUIRED if not record.get(key)]
    if missing:
        raise ValueError(f"{source}: `measured` lacks {', '.join(missing)}")
    return record


def build_markdown(record: Mapping[str, Any]) -> str:
    """The version and the commit of a record as markdown, linked to the repository.

    Args:
        record: The record (`require`).

    Returns:
        E.g. `sbmlsim-core [0.87.0](.../releases/tag/v0.87.0) (commit [4ac8526](...))`.
    """
    version = record["sbmlsim_core_version"]
    commit = record["commit"]
    if record.get("tag"):
        version = f"[{version}]({REPOSITORY}/releases/tag/{record['tag']})"
    text = (
        f"sbmlsim-core {version} (commit [{commit[:7]}]({REPOSITORY}/commit/{commit})"
    )
    if record.get("dirty"):
        text += " with local changes"
    return text + ")"


def day(record: Mapping[str, Any]) -> str:
    """The day of a record.

    Args:
        record: The record.

    Returns:
        The date, e.g. `2026-12-13`.
    """
    return str(record["date"])[:10]


def cpu_name(record: Mapping[str, Any]) -> str:
    """The processor of a record as a reader names it.

    Args:
        record: The record.

    Returns:
        The model name without the trademark signs, e.g. `12th Gen Intel Core i7-12700`.
    """
    name = re.sub(r"\((R|TM|tm|r)\)", "", record["host"]["cpu"])
    return re.sub(r"\s+", " ", name.replace(" CPU ", " ")).strip()


def load_range(record: Mapping[str, Any]) -> str:
    """The range of the load during a run.

    Args:
        record: The record.

    Returns:
        E.g. `1.3 to 7.4`.
    """
    load = record["load"]
    return f"{load['min_1m']:.1f} to {load['max_1m']:.1f}"
