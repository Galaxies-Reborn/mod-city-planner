"""Build the first-party City Planner native add-on from the pinned workspace."""
import argparse
import hashlib
import json
import os
import platform
from pathlib import Path
import subprocess
import tempfile
import zipfile

ROOT = Path(__file__).resolve().parents[1]
ENGINE = ROOT / "engine"
VERSION = "1.1.0"


def platform_id():
    systems = {"Windows": "win", "Darwin": "macos", "Linux": "linux"}
    machines = {"amd64": "x64", "x86_64": "x64", "arm64": "arm64", "aarch64": "arm64"}
    return systems[platform.system()] + "-" + machines[platform.machine().lower()]


def build(profile, output):
    target = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")).resolve()
    authority = target / "frontier-city-authority"
    subprocess.run(["cargo", "build", "--locked", "--target-dir", str(target),
                    "--profile", profile, "-p", "city-planner",
                    "--bin", "city-planner"], cwd=ROOT, check=True)
    subprocess.run(["cargo", "build", "--locked", "--target-dir", str(authority),
                    "--target", "wasm32-unknown-unknown", "-p", "frontier-city-server"],
                   cwd=ROOT, check=True)
    folder = "debug" if profile == "dev" else profile
    program = "city-planner.exe" if os.name == "nt" else "city-planner"
    payload = {
        program: target / folder / program,
        "frontier_city_server.wasm": authority / "wasm32-unknown-unknown/debug/frontier_city_server.wasm",
        "Orbitron-OFL.txt": ENGINE / "crates/poc-client/ui-fonts/orbitron/OFL.txt",
    }
    if os.name != "nt":
        payload["city_realm.py"] = ROOT / "tools/city_realm.py"
    else:
        payload["Start-FrontierCity.ps1"] = ROOT / "tools/Start-FrontierCity.ps1"
        payload["Start-CityPlanner.ps1"] = ROOT / "tools/Start-CityPlanner.ps1"
    payload.update({f"shaders/{p.name}": p for p in sorted((ENGINE / "assets/shaders").glob("*.wgsl"))})
    files = {}
    for name, path in payload.items():
        with path.open("rb") as stream:
            files[name] = hashlib.file_digest(stream, "sha256").hexdigest()
    manifest = dict(schema=1, id="city-planner", title="City Planner", version=VERSION,
                    client_api="swg-frontier-city/2", platform=platform_id(), files=files)
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=output.parent) as stage:
        archive = Path(stage) / output.name
        with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED, compresslevel=3) as bundle:
            bundle.writestr("mod.json", json.dumps(manifest, indent=2))
            for name, source in payload.items():
                bundle.write(source, name)
        os.replace(archive, output)
    print(output.resolve())


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--profile", choices=["dev", "play", "release"], default="play")
    parser.add_argument("--output", type=Path, default=ROOT / f".local/distribution/City-Planner-{VERSION}-{platform_id()}.zip")
    args = parser.parse_args()
    build(args.profile, args.output)
