"""Build and smoke-test the portable distribution without uploading any artifacts."""

import hashlib
import json
import os
import shutil
import subprocess
import sys
import tarfile
import tempfile
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def run(*args: str, cwd: Path = ROOT, data: bytes | None = None) -> bytes:
    """Check a build command and capture its standard output."""
    return subprocess.run(
        args, cwd=cwd, input=data, stdout=subprocess.PIPE, check=True
    ).stdout


def main() -> None:
    """Build matching artifacts in an empty staging directory."""
    cargo = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))
    version = cargo["workspace"]["package"]["version"]
    package = json.loads((ROOT / "js/package.json").read_bytes())
    if package["version"] != version:
        raise ValueError("Cargo and npm versions differ")
    dist = ROOT / "dist" / version
    if dist.exists():
        raise FileExistsError(f"Existing release directory: {dist}")
    dist.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=dist.parent) as tmp:
        stage = Path(tmp)
        run("cargo", "test", "--workspace", "--locked", "--quiet")
        run("cargo", "build", "--release", "--locked", "-p", "sbmlutils-cli")
        target = ROOT / os.environ.get("CARGO_TARGET_DIR", "target")
        exe = "sbmlutils.exe" if os.name == "nt" else "sbmlutils"
        binary = stage / exe
        shutil.copy2(target / "release" / exe, binary)
        request = b'{"op":"build","model":{"id":"portable"}}'
        if 'id="portable"' not in json.loads(run(str(binary), data=request))["result"]:
            raise ValueError("Unexpected CLI output")

        maturin = ("uvx", "maturin==1.16.0")
        run(*maturin, "sdist", "-o", str(stage))
        # Build the actual wheel from the source archive, without adjoining
        # repositories, submodules, links or paths to the development tree.
        with tempfile.TemporaryDirectory() as work:
            folder = Path(work)
            with tarfile.open(next(stage.glob("*.tar.gz"))) as source:
                source.extractall(folder, filter="data")
            source_root = next(folder.iterdir())
            run(
                *maturin,
                "build",
                "--locked",
                "--release",
                "--interpreter",
                sys.executable,
                "-o",
                str(stage),
                cwd=source_root,
            )
            wheel = next(stage.glob(f"sbmlutils_core-{version}-*.whl"))
            run("uv", "venv", "--python", sys.executable, str(folder / "venv"))
            py = (
                folder
                / "venv"
                / ("Scripts/python.exe" if os.name == "nt" else "bin/python")
            )
            run("uv", "pip", "install", "--python", str(py), str(wheel), "pytest")
            run(
                str(py),
                "-m",
                "pytest",
                "-q",
                "-x",
                "--tb=short",
                str(ROOT / "tests"),
                cwd=folder,
            )
            run(
                str(py),
                "-c",
                f"import sbmlutils_core as c; assert c.__version__ == {version!r}",
                cwd=folder,
            )

            npm = "npm.cmd" if os.name == "nt" else "npm"
            run(npm, "pack", "--pack-destination", str(stage), cwd=ROOT / "js")
            run(npm, "test", cwd=ROOT / "js")
            with tarfile.open(next(stage.glob("*.tgz"))) as package_tar:
                package_tar.extractall(folder, filter="data")
            run(
                "node",
                "--input-type=module",
                "-e",
                """
                import { createSbmlUtils } from './package/index.mjs';
                const core = await createSbmlUtils();
                const xml = core.build({id:'portable'});
                if (core.summary(xml).id !== 'portable') throw Error('npm smoke test');
            """,
                cwd=folder,
            )

        notes = ROOT / "release-notes" / f"{version}.md"
        shutil.copy2(notes, stage / notes.name)
        with (stage / "SHA256SUMS").open("w", encoding="utf-8", newline="\n") as sums:
            for file in sorted(stage.iterdir()):
                if file.name == "SHA256SUMS":
                    continue
                with file.open("rb") as stream:
                    digest = hashlib.file_digest(stream, "sha256").hexdigest()
                sums.write(f"{digest}  {file.name}\n")
        stage.rename(dist)
    print(dist)


if __name__ == "__main__":
    main()
