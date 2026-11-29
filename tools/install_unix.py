"""Install a verified City Planner release into the selected Unix game root."""
import argparse
import fcntl
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import shutil
import sys
import tarfile
import tempfile
from urllib.request import urlopen
import zipfile

HOSTS = {
    "linux-x64": ("x86_64-unknown-linux-gnu", "2188099ab1dde4a9a0ca88334fb10440eb9509bdcae93b4ef1147c7a66c8e702"),
    "linux-arm64": ("aarch64-unknown-linux-gnu", "9ab74fd7083efa25ff3dcf0d1039815968bd649816e0d210810c00b3ad227430"),
    "macos-x64": ("x86_64-apple-darwin", "2ffa8a4f417a19c123f2af50cba20b43331c61fe25306848391a5ad4f427969d"),
    "macos-arm64": ("aarch64-apple-darwin", "9b56140b88af8ba11277c24fbb8177d20196b19252ee6890390a3ab5f2773dea"),
}


def install_host(root, system):
    triple, digest = HOSTS[system]
    bindir = root / ".tools/spacetimedb/2.10.0/bin"
    bindir.mkdir(parents=True, exist_ok=True)
    if bindir.resolve() != bindir:
        raise ValueError("Unexpected redirected runtime directory.")
    dest = bindir / "spacetimedb-standalone"
    if dest.is_symlink():
        raise ValueError("Unexpected host symlink.")
    if dest.is_file():
        return
    url = f"https://github.com/clockworklabs/SpacetimeDB/releases/download/v2.10.0/spacetime-{triple}.tar.gz"
    with tempfile.TemporaryDirectory(dir=bindir) as tmp:
        archive = Path(tmp) / "release.tar.gz"
        with urlopen(url, timeout=120) as source, archive.open("xb") as out:
            shutil.copyfileobj(source, out)
        with archive.open("rb") as f:
            if hashlib.file_digest(f, "sha256").hexdigest() != digest:
                raise ValueError("SpacetimeDB download checksum mismatch.")
        with tarfile.open(archive) as tar:
            matches = [e for e in tar if e.isfile() and Path(e.name).name == dest.name and e.size <= 512 * 1024**2]
            if len(matches) != 1:
                raise ValueError("Invalid host inventory.")
            exe = Path(tmp) / dest.name
            with tar.extractfile(matches[0]) as source, exe.open("xb") as out:
                shutil.copyfileobj(source, out)
            exe.chmod(0o755)
            os.replace(exe, dest)


def install(root, package, local):
    platform_id = {"linux": "linux", "darwin": "macos"}[sys.platform] + "-" + {"aarch64": "arm64", "arm64": "arm64", "x86_64": "x64"}[platform.machine().lower()]
    root = root.resolve(strict=True)
    if not (root / "kit.json").is_file() and not (root / "tools/Start-Game.ps1").is_file():
        raise ValueError("Choose a Galaxies Reborn game root.")
    mods = root / "mods"
    mods.mkdir(exist_ok=True)
    if mods.resolve() != mods:
        raise ValueError("Unexpected mods directory.")
    dest = mods / "city-planner"
    backup = mods / ".city-planner-backup"
    with (mods / ".city-planner-install.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        if dest.is_symlink() or backup.is_symlink():
            raise ValueError("Unexpected redirected mod path.")
        if backup.exists() and not dest.exists():
            backup.rename(dest)
        with tempfile.TemporaryDirectory(dir=mods) as tmp, zipfile.ZipFile(package) as bundle:
            stage = Path(tmp) / "city-planner"
            stage.mkdir()
            entries = bundle.infolist()
            required = {"mod.json", "city-planner", "city_realm.py", "frontier_city_server.wasm", "Orbitron-OFL.txt"}
            names = {e.filename for e in entries}
            if len(names) != len(entries) or not required < names or len(names) > 135:
                raise ValueError("Invalid City Planner archive inventory.")
            for e in entries:
                if e.filename not in required and not re.fullmatch(r"shaders/[a-z0-9_-]+\.wgsl", e.filename):
                    raise ValueError("Unexpected package entry.")
                limit = {"city-planner": 512<<20, "frontier_city_server.wasm": 16<<20}.get(e.filename, 256<<10)
                if not 0 < e.file_size <= limit:
                    raise ValueError("Invalid package entry size.")
            manifest = json.loads(bundle.read("mod.json"))
            if (manifest["schema"], manifest["id"], manifest["client_api"], manifest["platform"]) != (1, "city-planner", "swg-frontier-city/2", platform_id) or set(manifest["files"]) != names - {"mod.json"}:
                raise ValueError("Incompatible City Planner platform or manifest.")
            for e in entries:
                target = stage / e.filename
                target.parent.mkdir(exist_ok=True)
                with bundle.open(e) as source, target.open("xb") as out:
                    shutil.copyfileobj(source, out)
                if e.filename != "mod.json":
                    with target.open("rb") as f:
                        if hashlib.file_digest(f, "sha256").hexdigest() != manifest["files"][e.filename]:
                            raise ValueError(f"Checksum mismatch for {e.filename}")
            (stage / "city-planner").chmod(0o755)
            if local:
                install_host(root, platform_id)
            if backup.exists():
                shutil.rmtree(backup)
            if dest.exists():
                dest.rename(backup)
            try:
                stage.rename(dest)
            except OSError:
                if backup.exists():
                    backup.rename(dest)
                raise
            if backup.exists():
                shutil.rmtree(backup)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("package", type=Path)
    parser.add_argument("--skip-local-host", action="store_true")
    args = parser.parse_args()
    install(args.root, args.package, not args.skip_local_host)
