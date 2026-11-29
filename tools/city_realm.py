"""Start or verify this installation's loopback SpacetimeDB realm on Linux/macOS."""
import fcntl
import hashlib
import json
import os
from pathlib import Path
import socket
import subprocess
import sys
import time
from urllib.error import HTTPError, URLError
from urllib.request import Request, ProxyHandler, build_opener

HTTP = build_opener(ProxyHandler({}))
DB = "/v1/database/swg-frontier-city-v1"


def call(url, method="GET", body=None, token=None, mime="application/json"):
    headers = {"Content-Type": mime}
    if token:
        headers["Authorization"] = "Bearer " + token
    with HTTP.open(Request(url, body, headers, method=method), timeout=60) as response:
        return json.load(response)


def store(path, data):
    stage = path.with_suffix(".new")
    with stage.open("w") as f:
        json.dump(data, f)
        f.flush()
        os.fsync(f.fileno())
    os.replace(stage, path)


def host_listens(pid, port):
    # Check the actual listener before disclosing the publisher credential.
    if sys.platform == "darwin":
        result = subprocess.run(["/usr/sbin/lsof", "-a", "-nP", "-p", str(pid), "-iTCP:" + str(port), "-sTCP:LISTEN", "-Fn"], capture_output=True, text=True)
        return result.returncode == 0 and f"n127.0.0.1:{port}" in result.stdout.splitlines()
    fds = Path("/proc") / str(pid) / "fd"
    inodes = set()
    try:
        for fd in fds.iterdir():
            try:
                inodes.add(os.readlink(fd))
            except FileNotFoundError:
                pass
    except FileNotFoundError:
        return False
    for line in Path("/proc/net/tcp").read_text().splitlines()[1:]:
        fields = line.split()
        if fields[1] == f"0100007F:{port:04X}" and fields[3] == "0A" and f"socket:[{fields[9]}]" in inodes:
            return True
    return False


def run(host, root):
    version = subprocess.check_output([host, "--version"], text=True)
    if "spacetimedb tool version 2.10.0;" not in version:
        raise ValueError("Select SpacetimeDB standalone 2.10.0.")
    os.umask(0o077)
    runtime = root / ".local/frontier-city"
    runtime.mkdir(parents=True, exist_ok=True)
    if runtime.resolve() != runtime or runtime.stat().st_uid != os.getuid():
        raise ValueError("Invalid realm directory.")
    runtime.chmod(0o700)
    with (runtime / "startup.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        host_file = runtime / "host.json"
        receipt = json.loads(host_file.read_bytes()) if host_file.exists() else {}
        port, pid = receipt.get("port", 38176), receipt.get("pid", 0)
        if not 38176 <= port <= 38199:
            raise ValueError("Invalid realm port.")
        if not (pid and host_listens(pid, port)):
            priv, pub = runtime / "host.pk8", runtime / "host.pub"
            if not priv.exists() and not pub.exists() and not (runtime / "data").exists():
                subprocess.run(["openssl", "genpkey", "-algorithm", "EC", "-pkeyopt", "ec_paramgen_curve:P-256", "-out", priv], check=True)
                subprocess.run(["openssl", "pkey", "-in", priv, "-pubout", "-out", pub], check=True)
            if not priv.is_file() or not pub.is_file():
                raise ValueError("Restore the original realm keys before starting the host.")
            if pid and Path("/proc", str(pid), "exe").exists() and Path("/proc", str(pid), "exe").resolve() == host:
                raise ValueError("The existing realm process has lost its listener.")
            for candidate in dict.fromkeys([port, *range(38176, 38200)]):
                with socket.socket() as sock:
                    try:
                        sock.bind(("127.0.0.1", candidate))
                        port = candidate
                        break
                    except OSError:
                        continue
            else:
                raise ValueError("No free city realm port.")
            with (runtime / "standalone.log").open("ab") as log:
                proc = subprocess.Popen([host, "start", "--listen-addr", f"127.0.0.1:{port}", "--data-dir", runtime / "data",
                    "--jwt-priv-key-path", priv, "--jwt-pub-key-path", pub, "--page_pool_max_size", "268435456", "--non-interactive"],
                    cwd=root, start_new_session=True, stdin=subprocess.DEVNULL, stdout=log, stderr=log)
            for _ in range(150):
                if proc.poll() is not None:
                    raise ValueError("Realm exited. See .local/frontier-city/standalone.log.")
                if host_listens(proc.pid, port):
                    break
                time.sleep(.1)
            else:
                proc.terminate()
                raise ValueError("Timed out starting the city realm.")
            store(host_file, {"pid": proc.pid, "port": port})
        endpoint = f"http://127.0.0.1:{port}"
        database = endpoint + DB
        pin_file, pending, publisher = (runtime / n for n in ("module.json", "pending.json", "publisher.json"))
        pin = json.loads(pin_file.read_bytes()) if pin_file.exists() else None
        try:
            identity = call(database)["database_identity"]["__identity__"]
        except HTTPError as e:
            if e.code != 404 or pin:
                raise
            identity = None
        if pin and pin["database"] != identity:
            raise ValueError("Database identity differs from its saved receipt.")
        if not publisher.exists():
            if identity:
                raise ValueError("Restore the publisher identity for this realm.")
            store(publisher, call(endpoint + "/v1/identity", "POST", b""))
        token = json.loads(publisher.read_bytes())["token"]
        def live_digest():
            result = call(database + "/sql", "POST", b"SELECT program_bytes FROM st_module", token, "text/plain")
            return hashlib.sha256(bytes.fromhex(result[0]["rows"][0][0])).hexdigest()
        live = live_digest() if identity else None
        journal = json.loads(pending.read_bytes()) if pending.exists() else {}
        if live and live != (pin or {}).get("sha256") and live != journal.get("sha256"):
            raise ValueError("Running realm differs from the installed module receipt.")
        wasm = (root / "mods/city-planner/frontier_city_server.wasm").read_bytes()
        digest = hashlib.sha256(wasm).hexdigest()
        if digest != live:
            store(pending, {"sha256": digest})
            result = call(database + "?clear=false", "PUT", wasm, token, "application/wasm")
            if "Success" not in result or live_digest() != digest:
                raise ValueError("Realm publication verification failed.")
        current = call(database)["database_identity"]["__identity__"]
        if identity and current != identity:
            raise ValueError("Realm identity changed during publication.")
        store(pin_file, {"schema": 1, "database": current, "sha256": digest, "host": "2.10.0"})
        pending.unlink(missing_ok=True)


if __name__ == "__main__":
    run(Path(sys.argv[1]).resolve(strict=True), Path.cwd().resolve())
