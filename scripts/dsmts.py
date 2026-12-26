# /// script
# requires-python = ">=3.12"
# dependencies = []
# ///
"""The stochastic cases of the SBML Test Suite for `sbmlsim-core dsmts`.

    python scripts/dsmts.py download

Downloads the stochastic cases of the release `VERSION` of the SBML Test Suite (the Discrete
Stochastic Model Test Suite and the cases of the distributions of the package distrib), checks
the archive against `SHA256` and unpacks its cases into `~/.cache/sbmlsim/dsmts/<version>`
(`SBMLSIM_DSMTS_PATH` names another directory), where `crates/cli/tests/dsmts.rs` reads them.
The directory is printed, for `sbmlsim-core dsmts <directory>`. A version which is cached
already is not downloaded again. The cases are downloaded, never committed.
"""

import argparse
import hashlib
import io
import os
import shutil
import sys
import tempfile
import urllib.request
import zipfile
from pathlib import Path

VERSION = "3.5.0"
URL = (
    "https://github.com/sbmlteam/sbml-test-suite/releases/download/"
    "{version}/stochastic_tests_v{version}.zip"
)
SHA256 = "e0054fbd340808093eb0a0c623b6f6773cfe577e6b60135935fdbdb7a0ee5a2e"
#: the directory of the cases in the archive
PREFIX = "stochastic/"
#: the file of the cache which names the version of its cases
MARKER = "SUITE_VERSION"


def cache_path(version: str = VERSION) -> Path:
    """The directory of the cases of a version."""
    if "SBMLSIM_DSMTS_PATH" in os.environ:
        return Path(os.environ["SBMLSIM_DSMTS_PATH"])
    base = Path(os.environ.get("XDG_CACHE_HOME", Path.home() / ".cache"))
    return base / "sbmlsim" / "dsmts" / version


def download(archive: Path | None = None) -> Path:
    """Downloads (or reads `archive`), checks and unpacks the cases, once."""
    target = cache_path()
    if (target / MARKER).is_file():
        print(target)
        return target
    if archive is None:
        with urllib.request.urlopen(
            URL.format(version=VERSION), timeout=120
        ) as response:
            data = response.read()
    else:
        data = archive.read_bytes()
    digest = hashlib.sha256(data).hexdigest()
    if digest != SHA256:
        sys.exit(f"the archive has the sha256 {digest}, not {SHA256}")
    bundle = zipfile.ZipFile(io.BytesIO(data))
    target.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=target.parent) as staging:
        unpacked = Path(staging) / "cases"
        for member in bundle.infolist():
            if not member.filename.startswith(PREFIX) or member.is_dir():
                continue
            relative = Path(member.filename[len(PREFIX) :])
            if relative.is_absolute() or ".." in relative.parts:
                sys.exit(f"the archive holds the path {member.filename}")
            path = unpacked / relative
            path.parent.mkdir(parents=True, exist_ok=True)
            with bundle.open(member) as source, path.open("wb") as sink:
                shutil.copyfileobj(source, sink)
        (unpacked / MARKER).write_text(VERSION + "\n", encoding="utf-8")
        if target.exists():
            shutil.rmtree(target)
        unpacked.rename(target)
    print(target)
    return target


def main() -> None:
    """Run the command of the command line."""
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    commands = parser.add_subparsers(dest="command", required=True)
    fetch = commands.add_parser("download", help="download and unpack the cases")
    fetch.add_argument(
        "--archive",
        type=Path,
        help="the archive of the release, instead of downloading it (a machine without network)",
    )
    arguments = parser.parse_args()
    if arguments.command == "download":
        download(arguments.archive)


if __name__ == "__main__":
    main()
