#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR GPL-2.0-only
"""Generate src/tables.rs from data/DerivedGeneralCategory-16.0.0.txt."""

from pathlib import Path

ABBR_TO_VARIANT = {
    "Pe": "ClosePunctuation",
    "Pc": "ConnectorPunctuation",
    "Cc": "Control",
    "Sc": "CurrencySymbol",
    "Pd": "DashPunctuation",
    "Nd": "DecimalNumber",
    "Me": "EnclosingMark",
    "Pf": "FinalPunctuation",
    "Cf": "Format",
    "Pi": "InitialPunctuation",
    "Nl": "LetterNumber",
    "Zl": "LineSeparator",
    "Ll": "LowercaseLetter",
    "Sm": "MathSymbol",
    "Lm": "ModifierLetter",
    "Sk": "ModifierSymbol",
    "Mn": "NonspacingMark",
    "Ps": "OpenPunctuation",
    "Lo": "OtherLetter",
    "No": "OtherNumber",
    "Po": "OtherPunctuation",
    "So": "OtherSymbol",
    "Zp": "ParagraphSeparator",
    "Co": "PrivateUse",
    "Zs": "SpaceSeparator",
    "Mc": "SpacingMark",
    "Cs": "Surrogate",
    "Lt": "TitlecaseLetter",
    "Cn": "Unassigned",
    "Lu": "UppercaseLetter",
}

CRATE_ROOT = Path(__file__).resolve().parent.parent
DATA_FILE = CRATE_ROOT / "data" / "DerivedGeneralCategory-16.0.0.txt"
OUT_FILE = CRATE_ROOT / "src" / "tables.rs"


def parse_ranges(text: str) -> list[tuple[int, int, str]]:
    raw: list[tuple[int, int, str]] = []
    for line in text.splitlines():
        body = line.split("#", 1)[0].strip()
        if not body:
            continue
        code_part, cat_part = [part.strip() for part in body.split(";", 1)]
        if ".." in code_part:
            start_s, end_s = code_part.split("..", 1)
            start = int(start_s, 16)
            end = int(end_s, 16)
        else:
            start = end = int(code_part, 16)
        variant = ABBR_TO_VARIANT[cat_part]
        raw.append((start, end, variant))

    raw.sort(key=lambda item: item[0])

    # Verify complete non-overlapping coverage of 0..=0x10FFFF.
    expected = 0
    for start, end, _ in raw:
        assert start == expected, f"gap or overlap at {expected:#x}, got {start:#x}"
        assert start <= end <= 0x10FFFF
        expected = end + 1
    assert expected == 0x110000, f"incomplete coverage: ended at {expected:#x}"

    merged: list[tuple[int, int, str]] = []
    for start, end, variant in raw:
        if merged and merged[-1][2] == variant and merged[-1][1] + 1 == start:
            prev_start, _, _ = merged[-1]
            merged[-1] = (prev_start, end, variant)
        else:
            merged.append((start, end, variant))
    return merged


def main() -> None:
    ranges = parse_ranges(DATA_FILE.read_text(encoding="utf-8"))
    lines = [
        "// SPDX-License-Identifier: (MIT OR GPL-2.0-only) AND Unicode-3.0",
        "// Generated from data/DerivedGeneralCategory-16.0.0.txt by scripts/generate_tables.py.",
        "// Unicode 16.0.0 General Category table.",
        "",
        "#[non_exhaustive]",
        "#[derive(Clone, Copy, Debug, Hash, Eq, PartialEq)]",
        "pub enum GeneralCategory {",
    ]
    for variant in sorted(ABBR_TO_VARIANT.values()):
        lines.append(f"    {variant},")
    lines.extend(
        [
            "}",
            "",
            "pub const GENERAL_CATEGORY: &[(u32, u32, GeneralCategory)] = &[",
        ]
    )
    for start, end, variant in ranges:
        lines.append(f"    (0x{start:04X}, 0x{end:04X}, GeneralCategory::{variant}),")
    lines.append("];")
    lines.append("")
    OUT_FILE.parent.mkdir(parents=True, exist_ok=True)
    OUT_FILE.write_text("\n".join(lines), encoding="utf-8", newline="\n")
    print(f"Generated {OUT_FILE} with {len(ranges)} merged ranges.")


if __name__ == "__main__":
    main()
