// SPDX-License-Identifier: (MIT OR GPL-2.0-only) AND Unicode-3.0

//! Look up the Unicode General Category for a `char`.
//!
//! Tables are generated from the official Unicode 16.0.0 Character Database
//! (`data/DerivedGeneralCategory-16.0.0.txt`).

#![no_std]
#![forbid(unsafe_code)]

use core::cmp::Ordering;

mod tables;
pub use tables::{GENERAL_CATEGORY, GeneralCategory};

/// The version of Unicode that this crate's tables were generated from.
pub const UNICODE_VERSION: (u64, u64, u64) = (16, 0, 0);

/// Looks up the Unicode General Category for `chr`.
pub fn get_general_category(chr: char) -> GeneralCategory {
    let cp = chr as u32;
    let idx = GENERAL_CATEGORY
        .binary_search_by(|&(start, end, _)| {
            if cp < start {
                Ordering::Greater
            } else if cp > end {
                Ordering::Less
            } else {
                Ordering::Equal
            }
        })
        .expect("Unicode 0..=0x10FFFF is fully covered by GENERAL_CATEGORY");
    GENERAL_CATEGORY[idx].2
}

impl GeneralCategory {
    /// Returns the two-letter Unicode General Category abbreviation.
    pub fn abbreviation(&self) -> &'static str {
        match self {
            GeneralCategory::ClosePunctuation => "Pe",
            GeneralCategory::ConnectorPunctuation => "Pc",
            GeneralCategory::Control => "Cc",
            GeneralCategory::CurrencySymbol => "Sc",
            GeneralCategory::DashPunctuation => "Pd",
            GeneralCategory::DecimalNumber => "Nd",
            GeneralCategory::EnclosingMark => "Me",
            GeneralCategory::FinalPunctuation => "Pf",
            GeneralCategory::Format => "Cf",
            GeneralCategory::InitialPunctuation => "Pi",
            GeneralCategory::LetterNumber => "Nl",
            GeneralCategory::LineSeparator => "Zl",
            GeneralCategory::LowercaseLetter => "Ll",
            GeneralCategory::MathSymbol => "Sm",
            GeneralCategory::ModifierLetter => "Lm",
            GeneralCategory::ModifierSymbol => "Sk",
            GeneralCategory::NonspacingMark => "Mn",
            GeneralCategory::OpenPunctuation => "Ps",
            GeneralCategory::OtherLetter => "Lo",
            GeneralCategory::OtherNumber => "No",
            GeneralCategory::OtherPunctuation => "Po",
            GeneralCategory::OtherSymbol => "So",
            GeneralCategory::ParagraphSeparator => "Zp",
            GeneralCategory::PrivateUse => "Co",
            GeneralCategory::SpaceSeparator => "Zs",
            GeneralCategory::SpacingMark => "Mc",
            GeneralCategory::Surrogate => "Cs",
            GeneralCategory::TitlecaseLetter => "Lt",
            GeneralCategory::Unassigned => "Cn",
            GeneralCategory::UppercaseLetter => "Lu",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{GeneralCategory, get_general_category};

    #[test]
    fn basic_categories_and_abbreviations() {
        assert_eq!(get_general_category('A'), GeneralCategory::UppercaseLetter);
        assert_eq!(get_general_category('a'), GeneralCategory::LowercaseLetter);
        assert_eq!(get_general_category('a').abbreviation(), "Ll");
        assert_eq!(get_general_category('.'), GeneralCategory::OtherPunctuation);
        assert_eq!(get_general_category('カ'), GeneralCategory::OtherLetter);
        assert_eq!(get_general_category('🦳'), GeneralCategory::OtherSymbol);
        assert_eq!(
            get_general_category('\u{0301}'),
            GeneralCategory::NonspacingMark
        );
    }
}
