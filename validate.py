"""Validate this repository's root mod.json and its exact file inventory."""
import hashlib
import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent
SLUG = re.compile(r"[a-z0-9-]{1,64}")
VERSION = re.compile(r"[0-9]+\.[0-9]+\.[0-9]+")
EXTENSIONS = {"appearance": "ans apt ash lat lmg lod mgn mlod msh pob prt sat skt",
              "clientdata": "cdf iff", "creation": "iff", "object": "iff", "interiorlayout": "ilf",
              "datatables": "iff", "effect": "eft", "palette": "pal", "shader": "sht",
              "snapshot": "ws", "terrain": "trn", "texture": "dds tga",
              # A module's own launcher files: panel videos and posters. Never mounted into the client.
              "launcher": "mp4 jpg png"}
DEVICES = {"con", "prn", "aux", "nul", *(f"{p}{n}" for p in ("com", "lpt") for n in range(1, 10))}
# The client modes a module may start, as the launcher knows them.
MODULE_MODES = {"frontier_city"}
OPTION_KEYS = {"id", "title", "description", "kind", "default", "choices"}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def label(text, limit):
    return isinstance(text, str) and len(text.encode()) <= limit and not any(ord(c) < 32 for c in text)


def validate_module(data, declared):
    module = data.get("module")
    require(isinstance(module, dict) and set(module) <= {"launch", "menu", "panel", "footage"} and {"launch", "menu", "panel"} <= set(module), "A module needs launch, menu and panel")
    require(module["launch"] in MODULE_MODES, "Unknown client mode for this launcher: " + str(module["launch"]))
    menu, panel = module["menu"], module["panel"]
    require(set(menu) == {"name", "state", "color"} and menu["name"].strip() and label(menu["name"], 40) and label(menu["state"], 40)
            and re.fullmatch(r"#[0-9a-fA-F]{6}", menu["color"]), "Invalid module menu entry")
    require(set(panel) == {"kicker", "pitch"} and label(panel["kicker"], 60) and label(panel["pitch"], 400), "Invalid module panel")
    footage = module.get("footage", [])
    require(isinstance(footage, list) and len(footage) <= 16 and all(
        isinstance(p, str) and p.startswith("launcher/") and p.endswith(".mp4") and p in declared for p in footage), "Module footage must be declared launcher/*.mp4 files")


def validate_options(options):
    require(isinstance(options, list) and len(options) <= 16, "Too many options")
    ids = set()
    for option in options:
        require(isinstance(option, dict) and {"id", "title", "kind", "default"} <= set(option) <= OPTION_KEYS
                and re.fullmatch(r"[a-z0-9-]{1,32}", option["id"]) and option["id"] not in ids
                and option["title"].strip() and label(option["title"], 80) and label(option.get("description", ""), 400), "Invalid option")
        ids.add(option["id"])
        if option["kind"] == "toggle":
            require("choices" not in option and isinstance(option["default"], bool), "A toggle needs a true or false default")
        else:
            choices = option.get("choices", [])
            require(option["kind"] == "choice" and 2 <= len(choices) <= 16 and len({c["id"] for c in choices}) == len(choices)
                    and all(set(c) == {"id", "title"} and re.fullmatch(r"[a-z0-9-]{1,32}", c["id"]) and label(c["title"], 80) for c in choices)
                    and option["default"] in {c["id"] for c in choices}, "A choice needs 2 to 16 choices and one of them as default")


def validate():
    data = json.loads((ROOT / "mod.json").read_bytes())
    keys = {"id", "schema", "version", "title", "description", "eras", "categories", "dependencies", "files"}
    require(keys <= set(data) <= keys | {"planets", "requires_kit", "options", "kind", "module"} and data["schema"] == 1, "Unsupported manifest")
    kind = data.get("kind", "addon")
    require(kind in {"addon", "module"}, "kind is addon or module")
    require(SLUG.fullmatch(data["id"]) and data["id"] not in DEVICES and VERSION.fullmatch(data["version"]), "Invalid package identity")
    require(data["title"].strip() and len(data["title"].encode()) <= 120 and len(data["description"].encode()) <= 1200, "Invalid labels")
    require(0 < len(data["eras"]) <= 3 and set(data["eras"]) <= {"pre-cu", "cu", "nge"}, "Invalid eras")
    require(0 < len(data["categories"]) <= 5 and set(data["categories"]) <= {"skin", "animation", "building", "planet", "vehicle"}, "Invalid categories")
    if "requires_kit" in data:
        kit = data["requires_kit"]
        require(set(kit) == {"id", "version"} and SLUG.fullmatch(kit["id"]) and VERSION.fullmatch(kit["version"]), "Invalid base kit dependency")
    validate_options(data.get("options", []))
    deps = set()
    for dep in data["dependencies"]:
        require(set(dep) == {"id", "version"} and SLUG.fullmatch(dep["id"]) and VERSION.fullmatch(dep["version"]) and dep["id"] not in deps | {data["id"]}, "Invalid dependency")
        deps.add(dep["id"])
    require(len(deps) <= 32 and 0 < len(data["files"]) <= 1024, "Package limits exceeded")
    declared = set()
    total = 0
    for item in data["files"]:
        path = item["path"]
        parts = path.split("/")
        require(set(item) == {"path", "bytes", "sha256"} and len(path) <= 240 and len(parts) >= 2 and path not in declared, "Invalid or repeated file")
        require(all(re.fullmatch(r"[a-z0-9_-][a-z0-9_.-]*", p) and not p.endswith(".") and p.split(".")[0] not in DEVICES for p in parts), "Unsafe path")
        require(parts[-1].rsplit(".", 1)[-1] in EXTENSIONS.get(parts[0], "").split() and (parts[0] != "datatables" or path.startswith("datatables/customization/")), "Unsupported resource")
        require(parts[0] != "launcher" or kind == "module", "Only a module may carry launcher/ files")
        source = ROOT / "files" / path
        require(not any(p.is_symlink() for p in (source, *source.parents)) and source.is_file(), "Expected ordinary file")
        require(0 < source.stat().st_size == item["bytes"] <= 32 * 1024**2, "Size mismatch")
        with source.open("rb") as stream:
            require(hashlib.file_digest(stream, "sha256").hexdigest() == item["sha256"], "Hash mismatch")
        total += item["bytes"]
        declared.add(path)
    require(total <= 512 * 1024**2 and declared == {p.relative_to(ROOT / "files").as_posix() for p in (ROOT / "files").rglob("*") if p.is_file()}, "Payload or inventory mismatch")
    if kind == "module":
        validate_module(data, declared)
    else:
        require("module" not in data, "Only a module (kind \"module\") has a module entry")
    for planet in data.get("planets", []):
        name = planet["id"]
        require(data["eras"] == ["pre-cu"] and SLUG.fullmatch(name) and {f"terrain/{name}.trn", f"snapshot/{name}.ws"} <= declared, "Custom planet needs matching terrain and snapshot")
    print(f'{data["id"]} {data["version"]} ({kind}): {len(declared)} verified files')


if __name__ == "__main__":
    try:
        validate()
    except (OSError, ValueError, TypeError, KeyError) as error:
        sys.exit(str(error))
