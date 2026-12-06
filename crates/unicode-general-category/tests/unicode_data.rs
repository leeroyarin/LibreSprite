// SPDX-License-Identifier: GPL-2.0-only

use unicode_general_category::get_general_category;

#[test]
fn matches_official_unicode_16_derived_general_category_file() {
    let text = include_str!("../data/DerivedGeneralCategory-16.0.0.txt");
    let mut expected = vec![""; 0x110000];
    for line in text.lines() {
        let body = line.split('#').next().unwrap_or("").trim();
        if body.is_empty() {
            continue;
        }
        let (range, cat) = body.split_once(';').expect("valid UCD semicolon line");
        let range = range.trim();
        let cat = cat.trim();
        let (start, end) = if let Some((s, e)) = range.split_once("..") {
            (
                u32::from_str_radix(s, 16).unwrap(),
                u32::from_str_radix(e, 16).unwrap(),
            )
        } else {
            let cp = u32::from_str_radix(range, 16).unwrap();
            (cp, cp)
        };
        for cp in start..=end {
            expected[cp as usize] = cat;
        }
    }

    for (cp, expected_abbr) in expected.iter().enumerate() {
        assert!(!expected_abbr.is_empty(), "missing U+{cp:04X}");
        if let Some(ch) = char::from_u32(cp as u32) {
            let got = get_general_category(ch).abbreviation();
            assert_eq!(got, *expected_abbr, "mismatch at U+{cp:04X}");
        }
    }
}
