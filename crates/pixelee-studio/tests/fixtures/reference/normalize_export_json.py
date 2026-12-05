#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-only
"""Normalize LibreSprite / Pixelee Studio sprite-sheet export JSON for cross-engine comparison."""

import argparse
import copy
import json
from pathlib import Path, PureWindowsPath


def normalize_image_ref(value: str) -> str:
    # Handle both Windows and POSIX separators regardless of host OS.
    if not value:
        return ""
    return PureWindowsPath(value.replace("/", "\\")).name


def normalize_export_json(doc: dict) -> dict:
    if not isinstance(doc, dict):
        raise TypeError(f"export JSON root must be an object, got {type(doc).__name__}")
    out = copy.deepcopy(doc)
    meta = out.get("meta")
    if isinstance(meta, dict):
        if "app" in meta:
            meta["app"] = "<app>"
        if "version" in meta:
            meta["version"] = "<version>"
        if isinstance(meta.get("image"), str):
            meta["image"] = normalize_image_ref(meta["image"])
    return out


def compare_export_json(expected: object, actual: object) -> list[str]:
    if not isinstance(expected, dict) or not isinstance(actual, dict):
        return [
            f"root type mismatch: expected={type(expected).__name__}, actual={type(actual).__name__}"
        ]

    norm_a = normalize_export_json(expected)
    norm_b = normalize_export_json(actual)
    diffs: list[str] = []

    keys_a = list(norm_a.keys())
    keys_b = list(norm_b.keys())
    if set(keys_a) != set(keys_b):
        missing = sorted(set(keys_a) - set(keys_b))
        extra = sorted(set(keys_b) - set(keys_a))
        diffs.append(f"top-level key mismatch: missing={missing}, extra={extra}")

    frames_a = norm_a.get("frames")
    frames_b = norm_b.get("frames")
    if isinstance(frames_a, dict) and isinstance(frames_b, dict):
        order_a = list(frames_a.keys())
        order_b = list(frames_b.keys())
        if order_a != order_b:
            diffs.append(f"frames key/order mismatch:\n  expected={order_a}\n  actual={order_b}")
    if frames_a != frames_b:
        diffs.append(f"frames mismatch:\n  expected={frames_a}\n  actual={frames_b}")

    if norm_a.get("meta") != norm_b.get("meta"):
        diffs.append(f"meta mismatch:\n  expected={norm_a.get('meta')}\n  actual={norm_b.get('meta')}")

    for key in sorted((set(keys_a) & set(keys_b)) - {"frames", "meta"}):
        if norm_a[key] != norm_b[key]:
            diffs.append(f"field {key!r} mismatch:\n  expected={norm_a[key]}\n  actual={norm_b[key]}")

    if not diffs and norm_a != norm_b:
        diffs.append(f"normalized JSON mismatch:\n  expected={norm_a}\n  actual={norm_b}")
    return diffs


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("input", type=Path, help="Export JSON to normalize")
    parser.add_argument("--compare", type=Path, help="Optional second export JSON to compare against")
    args = parser.parse_args()

    doc_a = json.loads(args.input.read_text(encoding="utf-8"))
    if args.compare:
        doc_b = json.loads(args.compare.read_text(encoding="utf-8"))
        diffs = compare_export_json(doc_a, doc_b)
        if diffs:
            print("\n".join(diffs))
            return 1
        print("Normalized export JSON matches.")
        return 0

    print(json.dumps(normalize_export_json(doc_a), indent=2, sort_keys=True))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
