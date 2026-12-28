"""Publish the crates of the workspace which are on crates.io, in the order of their dependencies.

    python3 scripts/publish_crates.py --list       # the crates in the order they are published
    python3 scripts/publish_crates.py --pending    # those whose version crates.io does not have
    python3 scripts/publish_crates.py --package    # pack and compile them all, nothing is uploaded
    python3 scripts/publish_crates.py --dry-run    # what a publication would do, nothing is uploaded
    python3 scripts/publish_crates.py              # publish

A crate is published when its manifest does not say `publish = false`. The order is the one of
the dependencies and build dependencies between them (`cargo metadata`); a dev-dependency names
its path alone, which cargo leaves out of the manifest it uploads, so it orders nothing. A crate
which depends on a crate of the workspace which is not published is refused.

A publication is idempotent: a crate whose version crates.io has is skipped, so a run which
failed half way is run again. After a crate is uploaded the script waits until the index of
crates.io serves the version, since the next crate is resolved against the index.

`--package` and `--dry-run` hand every crate to one call of cargo, which packs them, resolves
each against the packed ones and compiles it outside the workspace, as a dependent builds it:
the check of a pull request (job `lint` of `ci.yml`). One crate alone cannot be checked like
this while a crate it depends on is not on crates.io at the version of the workspace.

The token is cargo's: `CARGO_REGISTRY_TOKEN` or the credentials of `cargo login`. The script
neither reads nor prints it. The job `crates` of `publish.yml` runs the script with the token of
the trusted publishers of the crates. A crate which crates.io does not have yet cannot be made
by a trusted publisher: its first version is published with a token of an owner, by this script
on a checkout of the released commit (with the submodule, which `sbmlsim-csolvers` packs), and
its trusted publisher (this repository, the workflow `publish.yml`) is configured afterwards.
"""

from __future__ import annotations

import argparse
import json
import subprocess
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
USER_AGENT = "sbmlsim-core release"
#: how long the index may take to serve a version which was uploaded, in seconds
INDEX_TIMEOUT = 900


def workspace() -> list[dict]:
    """The packages of the workspace, as `cargo metadata` gives them."""
    output = subprocess.run(
        ["cargo", "metadata", "--no-deps", "--format-version", "1"],
        cwd=ROOT,
        check=True,
        capture_output=True,
        text=True,
    ).stdout
    return json.loads(output)["packages"]


def ordered(packages: list[dict]) -> list[dict]:
    """The published crates, every one after the crates of the workspace it depends on."""
    by_name = {package["name"]: package for package in packages}
    # `publish` is null for a crate of crates.io and a list of registries otherwise (`[]` for
    # `publish = false`)
    published = {
        name for name, package in by_name.items() if package["publish"] is None
    }
    needs: dict[str, set[str]] = {}
    for name in published:
        needs[name] = set()
        for dependency in by_name[name]["dependencies"]:
            other = dependency["name"]
            # a dependency of the workspace has a path; a dev-dependency is not uploaded
            if dependency.get("path") is None or other not in by_name:
                continue
            if dependency["kind"] == "dev":
                if dependency["req"] != "*":
                    sys.exit(
                        f"{name}: the dev-dependency {other} names a version, so cargo would "
                        "upload it; a dev-dependency of the workspace names its path alone"
                    )
                continue
            if other not in published:
                sys.exit(f"{name} depends on {other}, which is not published")
            if dependency["req"] == "*":
                sys.exit(
                    f"{name}: the dependency {other} names no version; use the entry of "
                    "[workspace.dependencies]"
                )
            needs[name].add(other)
    order: list[str] = []
    while needs:
        ready = sorted(name for name, others in needs.items() if others <= set(order))
        if not ready:
            sys.exit(f"a cycle of dependencies among {sorted(needs)}")
        order.extend(ready)
        for name in ready:
            del needs[name]
    return [by_name[name] for name in order]


def status(url: str) -> tuple[int, str]:
    """The status and the body of a GET, with the user agent crates.io asks for."""
    request = urllib.request.Request(url, headers={"User-Agent": USER_AGENT})
    try:
        with urllib.request.urlopen(request, timeout=60) as response:
            return response.status, response.read().decode()
    except urllib.error.HTTPError as error:
        return error.code, ""


def on_crates_io(name: str, version: str) -> bool:
    """Whether crates.io has this version of the crate."""
    code, _ = status(f"https://crates.io/api/v1/crates/{name}/{version}")
    if code == 200:
        return True
    if code == 404:
        return False
    sys.exit(f"crates.io answered {code} for {name} {version}")


def in_index(name: str, version: str) -> bool:
    """Whether the sparse index, which cargo resolves against, serves this version."""
    lower = name.lower()
    if len(lower) <= 2:
        path = f"{len(lower)}/{lower}"
    elif len(lower) == 3:
        path = f"3/{lower[0]}/{lower}"
    else:
        path = f"{lower[:2]}/{lower[2:4]}/{lower}"
    code, body = status(f"https://index.crates.io/{path}")
    if code != 200:
        return False
    return any(
        json.loads(line)["vers"] == version for line in body.splitlines() if line
    )


def wait_for_index(name: str, version: str) -> None:
    """Wait until the index serves the version, which the next crate is resolved against."""
    start = time.monotonic()
    while not in_index(name, version):
        if time.monotonic() - start > INDEX_TIMEOUT:
            sys.exit(
                f"the index of crates.io does not serve {name} {version} yet, run again"
            )
        time.sleep(10)


def cargo(*arguments: str) -> None:
    """Run cargo in the workspace, its output passed through, and stop when it fails."""
    print("+ cargo", *arguments, flush=True)
    result = subprocess.run(["cargo", *arguments], cwd=ROOT, check=False)
    if result.returncode != 0:
        sys.exit(result.returncode)


def main() -> None:
    """Parse the command line and list, check or publish the crates."""
    parser = argparse.ArgumentParser(description=(__doc__ or "").splitlines()[0])
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument(
        "--list", action="store_true", help="print the crates in their order"
    )
    mode.add_argument(
        "--pending",
        action="store_true",
        help="print the crates crates.io does not have",
    )
    mode.add_argument(
        "--package",
        action="store_true",
        help="pack and compile every crate, upload nothing",
    )
    mode.add_argument(
        "--dry-run", action="store_true", help="the publication without the uploads"
    )
    parser.add_argument(
        "--allow-dirty",
        action="store_true",
        help="pack a working tree with changes which are not committed (never for a release)",
    )
    arguments = parser.parse_args()

    crates = ordered(workspace())
    names = [crate["name"] for crate in crates]
    if arguments.list:
        print("\n".join(names))
        return
    dirty = ["--allow-dirty"] if arguments.allow_dirty else []
    selection = [argument for name in names for argument in ("-p", name)]
    if arguments.package:
        cargo("package", *selection, *dirty)
        return

    pending = []
    for crate in crates:
        if on_crates_io(crate["name"], crate["version"]):
            if not arguments.pending:
                print(
                    f"{crate['name']} {crate['version']} is on crates.io already, skipped"
                )
        else:
            pending.append(crate)
    if arguments.pending:
        print("\n".join(crate["name"] for crate in pending))
        return
    if arguments.dry_run:
        for crate in pending:
            print(f"{crate['name']} {crate['version']} would be published")
        cargo("publish", "--dry-run", *selection, *dirty)
        return
    for crate in pending:
        cargo("publish", "-p", crate["name"], *dirty)
        wait_for_index(crate["name"], crate["version"])
        print(f"{crate['name']} {crate['version']} is published", flush=True)
    if not pending:
        print("nothing to publish")


if __name__ == "__main__":
    main()
