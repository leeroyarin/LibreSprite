// SPDX-License-Identifier: GPL-2.0-only

#[allow(dead_code)]
#[path = "../../src/lib.rs"]
mod local_impl;

#[test]
fn matches_upstream_unicode_general_category_for_every_char() {
    assert_eq!(
        local_impl::UNICODE_VERSION,
        unicode_general_category::UNICODE_VERSION
    );

    let mut tested = 0usize;
    for ch in '\u{0}'..=char::MAX {
        let local = local_impl::get_general_category(ch);
        let upstream = unicode_general_category::get_general_category(ch);
        assert_eq!(
            local.abbreviation(),
            upstream.abbreviation(),
            "category mismatch at U+{:04X}",
            ch as u32
        );
        tested += 1;
    }
    assert_eq!(tested, 1_112_064);
}
