# /// script
# requires-python = ">=3.14"
# dependencies = []
# ///
"""Delete the entries of the GitHub Actions cache of this repository which no run restores again.

    uv run scripts/prune_caches.py --run-started 2026-11-29T01:20:00Z
    uv run scripts/prune_caches.py --caches caches.json --run-started 2026-11-29T01:20:00Z

The job `prune-caches` of `.github/workflows/ci.yml` runs it at the end of every run of a push
to `develop`, with `GITHUB_TOKEN` (permission `actions: write`) and `GITHUB_REPOSITORY`. The cache
of a repository has a limit of 10 GB, beyond which GitHub evicts the entries used least recently,
which may be the fresh ones of `develop`. An entry is deleted when

- a newer entry of its ref has the same key but for its last hash: the caches of rust
  (`v0-rust-<job>-<os>-<arch>-<hash of the environment>-<hash of the lock>`), of uv
  (`setup-uv-2-...-<hash>`, or `-<hash>-<suffix>`) and of the downloads (`wasi-sdk-...-<sha256>`) are restored by their
  key, or by the key without its hash, which takes the newest entry, so an older hash is
  restored again only by a pull request behind `develop`, which then takes the newest entry; or
- it was not used for `--days` days (3).

An entry which was created or used since `--run-started` is kept whatever its key: the job
passes the start of the oldest run of `develop` in progress, its own or one before it, so the
entries every such run saved and restored are kept, and those of the runs next to them.

`--caches` reads the entries from a file (the JSON of `GET /repos/{repo}/actions/caches`, one page
or a list of the entries) instead of the API and deletes nothing, which shows what a run would
delete.
"""

import argparse
import datetime
import json
import os
import re
import sys
import urllib.error
import urllib.request
from dataclasses import dataclass
from typing import Self

API = "https://api.github.com"
HASH = re.compile(r"^[0-9a-f]{8,}$")


@dataclass(frozen=True)
class Entry:
    """An entry of the cache, as the API lists it."""

    id: int
    key: str
    ref: str
    size: int
    created: datetime.datetime
    accessed: datetime.datetime

    @classmethod
    def from_api(cls, data: dict) -> Self:
        """The entry of an item of `actions_caches`."""
        return cls(
            id=data["id"],
            key=data["key"],
            ref=data["ref"],
            size=data["size_in_bytes"],
            created=timestamp(data["created_at"]),
            accessed=timestamp(data["last_accessed_at"]),
        )

    @property
    def prefix(self) -> str | None:
        """The key with its last hash replaced by `*`, if it has one.

        The hash is the last part of the key, but for a suffix of setup-uv
        (`cache-suffix`), which follows it.
        """
        parts = self.key.split("-")
        for i in reversed(range(len(parts))):
            if HASH.match(parts[i]):
                return "-".join([*parts[:i], "*", *parts[i + 1 :]])
        return None


def timestamp(text: str) -> datetime.datetime:
    """A time of the API (ISO 8601, `Z` or an offset)."""
    return datetime.datetime.fromisoformat(text.replace("Z", "+00:00"))


def to_delete(
    entries: list[Entry], run_started: datetime.datetime, cutoff: datetime.datetime
) -> list[tuple[Entry, str]]:
    """The entries no run restores again, each with the reason."""
    newest: dict[tuple[str, str], Entry] = {}
    for entry in entries:
        if entry.prefix is None:
            continue
        group = (entry.ref, entry.prefix)
        if group not in newest or entry.created > newest[group].created:
            newest[group] = entry
    deleted = []
    for entry in entries:
        if entry.created >= run_started or entry.accessed >= run_started:
            continue
        if entry.prefix is not None and newest[(entry.ref, entry.prefix)] is not entry:
            deleted.append(
                (entry, f"superseded by {newest[(entry.ref, entry.prefix)].key}")
            )
        elif entry.accessed < cutoff:
            deleted.append((entry, f"unused since {entry.accessed:%Y-%m-%d %H:%M}"))
    return deleted


def request(method: str, path: str, token: str) -> dict | None:
    """A call of the API of GitHub."""
    req = urllib.request.Request(
        f"{API}{path}",
        method=method,
        headers={
            "Accept": "application/vnd.github+json",
            "Authorization": f"Bearer {token}",
            "X-GitHub-Api-Version": "2022-11-28",
        },
    )
    with urllib.request.urlopen(req, timeout=60) as response:
        body = response.read()
    return json.loads(body) if body else None


def listed(repo: str, token: str) -> list[Entry]:
    """Every entry of the cache of the repository."""
    # by id: the pages are offsets, so an entry saved while they are read may shift one
    # entry onto two pages
    entries: dict[int, Entry] = {}
    page = 1
    while True:
        data = request(
            "GET", f"/repos/{repo}/actions/caches?per_page=100&page={page}", token
        )
        assert data is not None
        items = data["actions_caches"]
        for item in items:
            entry = Entry.from_api(item)
            entries[entry.id] = entry
        if len(items) < 100:
            return list(entries.values())
        page += 1


def delete(repo: str, token: str, entry: Entry) -> None:
    """Delete an entry; one which is gone already (evicted, or by another run) is fine."""
    try:
        request("DELETE", f"/repos/{repo}/actions/caches/{entry.id}", token)
    except urllib.error.HTTPError as error:
        if error.code != 404:
            raise


def gigabytes(entries: list[Entry]) -> str:
    """The size of the entries."""
    return f"{sum(entry.size for entry in entries) / 1e9:.2f} GB"


def main() -> int:
    """Prune the cache, or show what a run would delete."""
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument(
        "--run-started", required=True, help="the start of the run, ISO 8601"
    )
    parser.add_argument(
        "--days", type=float, default=3.0, help="unused for longer is deleted"
    )
    parser.add_argument("--caches", help="the entries from a file, nothing is deleted")
    args = parser.parse_args()
    run_started = timestamp(args.run_started)
    cutoff = datetime.datetime.now(datetime.UTC) - datetime.timedelta(days=args.days)

    if args.caches:
        with open(args.caches) as f:
            data = json.load(f)
        items = data["actions_caches"] if isinstance(data, dict) else data
        entries = [Entry.from_api(item) for item in items]
        repo = token = None
    else:
        repo = os.environ["GITHUB_REPOSITORY"]
        token = os.environ["GITHUB_TOKEN"]
        entries = listed(repo, token)

    deleted = to_delete(entries, run_started, cutoff)
    lines = [f"{len(entries)} entries, {gigabytes(entries)}"]
    for entry, reason in sorted(deleted, key=lambda pair: pair[0].key):
        lines.append(
            f"delete {entry.key} ({entry.ref}, {entry.size / 1e6:.0f} MB): {reason}"
        )
        if repo and token:
            delete(repo, token, entry)
    gone = {entry.id for entry, _ in deleted}
    kept = [entry for entry in entries if entry.id not in gone]
    lines.append(f"{len(kept)} entries kept, {gigabytes(kept)}")
    print("\n".join(lines))
    if summary := os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(summary, "a") as f:
            f.write(
                "## The cache of the repository\n\n```\n" + "\n".join(lines) + "\n```\n"
            )
    return 0


if __name__ == "__main__":
    sys.exit(main())
