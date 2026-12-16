#!/usr/bin/env python3
"""The rules of the firmware's structure, checked (docs/system-design.md, section 11).

Four rules are looked at in every file under src/:

  layers   a file uses only the layers its own layer may use
  length   a file has at most LIMIT lines
  globals  a file outside the layers that may keep them has no `static`
  hidden   no file tells the compiler to keep quiet about unused code
           (`allow(dead_code)`, `allow(unused...)`)

The tree does not keep these rules yet. What it breaks today is written
down in tools/structure-known.json; the check fails when anything gets
WORSE than that list or a new breach appears, and says so when something
got better. `--accept` rewrites the list from the tree as it is, and
refuses if anything got worse: the list can only shrink.

usage: structure.py            check
       structure.py --accept   take the tree as it is as the new list
       structure.py --accept --worse   the same, although something got worse
       structure.py --list     print every breach there is today
exit:  0 nothing worse than the list, 1 something is
"""
import json
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
SRC = ROOT / "src"
KNOWN = ROOT / "tools" / "structure-known.json"

# A file may be this long.
LIMIT = 500
# Generated data and tables: not written by hand, so not counted.
NOT_COUNTED = ("src/logic/font_data.rs",)

# What each layer may use. `logic` uses nothing and may be used by all;
# `log` is the log's buffer, written from every layer.
EVERYONE = {"logic", "log"}
MAY_USE = {
    "logic": set(),
    "log": {"logic"},
    "boot": set(),
    "hal": {"boot"},
    "drivers": {"hal", "boot"},
    "bus": set(),
    "system": {"bus", "drivers", "hal", "boot"},
    # A screen draws through `logic::font::Paint`.
    "ui": {"bus"},
    # Start-up and the board's pin list hand every chip to its owner.
    "top": None,
}
# What single files may use beyond that, and why.
MAY_USE_TOO = {
    # Waking the main task is the signal its interrupts give as well; the
    # Bluetooth chip's driver waits for it, so it lives in `hal::wake`.
    "src/bus/mod.rs": {"hal"},
    # The display task owns the panel and the touch controller, and gets
    # them handed here.
    "src/ui/display/mod.rs": {"drivers"},
}
# Layers that may keep global variables: the bus is made of them, boot
# works before anything else exists, the log's buffer is one.
GLOBALS_ALLOWED = {"bus", "boot", "log"}

COMMENT = re.compile(r"//[^\n]*|/\*.*?\*/", re.S)
USE = re.compile(r"\bcrate::([a-z_]+)")
HIDDEN = re.compile(r"#!?\[allow\((?:dead_code|unused)")
STATIC = re.compile(r"^\s*(?:pub(?:\([a-z]+\))?\s+)?static\s+(?:mut\s+)?[A-Z][A-Z0-9_]*\s*:", re.M)
TOP_FILES = {"main.rs", "board.rs", "start.rs"}


def layer_of(path):
    parts = path.relative_to(SRC).parts
    if len(parts) == 1:
        name = parts[0]
        if name in TOP_FILES:
            return "top"
        return name[:-3]  # src/log.rs is the layer `log`
    return parts[0]


def breaches():
    found = {"layers": {}, "length": {}, "globals": {}, "hidden": {}}
    layers = {layer_of(p) for p in SRC.rglob("*.rs")}
    for path in sorted(SRC.rglob("*.rs")):
        name = str(path.relative_to(ROOT))
        layer = layer_of(path)
        text = path.read_text(errors="replace")
        code = COMMENT.sub("", text)
        allowed = MAY_USE.get(layer, set())
        if allowed is not None:
            allowed = allowed | MAY_USE_TOO.get(name, set())
            for target in sorted(set(USE.findall(code))):
                if target not in layers or target == layer or target in EVERYONE or target in allowed:
                    continue
                key = f"{name} -> {target}"
                found["layers"][key] = len(re.findall(rf"\bcrate::{target}\b", code))
        lines = text.count("\n")
        if lines > LIMIT and name not in NOT_COUNTED:
            found["length"][name] = lines
        hidden = len(HIDDEN.findall(text))
        if hidden:
            found["hidden"][name] = hidden
        if layer not in GLOBALS_ALLOWED and name not in NOT_COUNTED:
            count = len(STATIC.findall(code))
            if count:
                found["globals"][name] = count
    return found


def main():
    now = breaches()
    if "--list" in sys.argv:
        for rule, items in now.items():
            print(f"{rule}: {len(items)} breaches")
            for key, value in items.items():
                print(f"  {key}: {value}")
        return 0
    known = json.loads(KNOWN.read_text()) if KNOWN.exists() else {}
    worse, better = [], []
    for rule, items in now.items():
        for key, value in items.items():
            before = known.get(rule, {}).get(key)
            if before is None:
                worse.append(f"{rule}: new: {key} ({value})")
            elif value > before:
                worse.append(f"{rule}: worse: {key} ({before} -> {value})")
            elif value < before:
                better.append(f"{rule}: better: {key} ({before} -> {value})")
        for key, before in known.get(rule, {}).items():
            if key not in items:
                better.append(f"{rule}: gone: {key} (was {before})")
    if "--accept" in sys.argv:
        # The first list is whatever the tree breaks when the check is new.
        # `--worse` takes a tree that got worse too: for a step that moves
        # things and says in its notes why a file grew by it.
        if worse and KNOWN.exists() and "--worse" not in sys.argv:
            print("structure: not accepted, the tree got worse than the list:")
            print("\n".join("  " + line for line in worse))
            return 1
        KNOWN.write_text(json.dumps(now, indent=1, sort_keys=True) + "\n")
        print(f"structure: list rewritten ({len(better)} entries better or gone)")
        return 0
    totals = ", ".join(f"{rule} {len(items)} (list {len(known.get(rule, {}))})" for rule, items in now.items())
    print(f"structure: breaches: {totals}")
    if better:
        print(f"structure: {len(better)} entries got better; take them with tools/structure.py --accept")
    if worse:
        print("structure: WORSE than the list:")
        print("\n".join("  " + line for line in worse))
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
