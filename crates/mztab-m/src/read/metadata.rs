//! Typing `MTD` metadata lines.

use alloc::vec::Vec;

use crate::diag::code::Code;
use crate::diag::finding::Detail;
use crate::meta::key::MtdKey;
use crate::model::meta_value::{MtdEntry, MtdValue};
use crate::tsv::mtd::mtd_value;
use crate::tsv::typing::{Cx, RawCell};
use crate::value::text::Raw;

/// Tracks seen non-repeating metadata keys without heap-allocated tree nodes.
///
/// The 9 non-repeating scalar keys occupy bits `0..9` of `scalars`; all other
/// non-repeating keys are indexed and stored in a sorted `Vec<MtdKey>`.
#[derive(Debug, Default)]
pub(super) struct SeenKeys {
    scalars: u16,
    indexed: Vec<MtdKey>,
}

impl SeenKeys {
    fn insert(&mut self, key: MtdKey) -> bool {
        if let Some(bit) = scalar_bit(key) {
            let mask = 1_u16 << bit;
            if self.scalars & mask != 0 {
                return false;
            }
            self.scalars |= mask;
            return true;
        }
        if self.indexed.last().is_none_or(|&last| last < key) {
            self.indexed.push(key);
            return true;
        }
        match self.indexed.binary_search(&key) {
            Ok(_) => false,
            Err(at) => {
                self.indexed.insert(at, key);
                true
            }
        }
    }
}

const fn scalar_bit(key: MtdKey) -> Option<u8> {
    Some(match key {
        MtdKey::Version => 0,
        MtdKey::Id => 1,
        MtdKey::Profile => 2,
        MtdKey::Title => 3,
        MtdKey::Description => 4,
        MtdKey::QuantificationMethod => 5,
        MtdKey::SmallMoleculeQuantificationUnit => 6,
        MtdKey::SmallMoleculeFeatureQuantificationUnit => 7,
        MtdKey::SmallMoleculeIdentificationReliability => 8,
        _ => return None,
    })
}

/// The cells of `text` after the first (the prefix), numbered from 2.
pub(super) fn cells(text: &str) -> impl Iterator<Item = RawCell<'_>> {
    let mut offset = 0;
    let mut number = 0_u32;
    text.split('\t')
        .map(move |cell| {
            number = number.saturating_add(1);
            let raw = RawCell {
                text: cell,
                number,
                offset,
            };
            offset += cell.len() + 1;
            raw
        })
        .skip(1)
}

/// Types an `MTD` line.
pub(super) fn metadata<'a>(
    cx: &mut Cx<'_>,
    seen: &mut SeenKeys,
    text: &'a str,
) -> (MtdEntry<'a>, bool) {
    let mut parts = cells(text);
    let Some(key) = parts.next() else {
        cx.report(Code::MtdCells, text.len(), 2, Detail::None);
        let entry = MtdEntry {
            key: Raw::new(""),
            value: Raw::new(""),
            trailing: Raw::new(""),
            typed: None,
        };
        return (entry, false);
    };
    let value = parts.next();
    let trailing = check_trailing_cells(cx, text, value, parts);
    let parsed = key.text.parse::<MtdKey>().ok();
    let placed = check_key_uniqueness(cx, seen, key, parsed);
    let typed = parsed.map(|k| {
        let val = value.map_or_else(
            || MtdValue::empty_invalid(k.kind()),
            |raw| mtd_value(cx, k.kind(), raw),
        );
        (k, val)
    });
    let entry = MtdEntry {
        key: Raw::new(key.text),
        value: Raw::new(value.map_or("", |v| v.text)),
        trailing: Raw::new(trailing),
        typed,
    };
    (entry, placed)
}

fn check_trailing_cells<'a>(
    cx: &mut Cx<'_>,
    text: &'a str,
    value: Option<RawCell<'a>>,
    mut parts: impl Iterator<Item = RawCell<'a>>,
) -> &'a str {
    let trailing_at = value.map_or(text.len(), |v| v.offset + v.text.len());
    let trailing = text.get(trailing_at..).unwrap_or_default();
    if let Some(extra) = parts.find(|cell| !cell.text.is_empty()) {
        cx.report(Code::MtdCells, extra.offset, extra.number, Detail::None);
    } else if !trailing.is_empty() {
        cx.report(
            Code::TrailingEmptyCells,
            trailing_at + 1,
            value.map_or(3, |v| v.number + 1),
            Detail::None,
        );
    }
    if value.is_none() {
        cx.report(Code::MtdCells, text.len(), 3, Detail::None);
    }
    trailing
}

fn check_key_uniqueness(
    cx: &mut Cx<'_>,
    seen: &mut SeenKeys,
    key: RawCell<'_>,
    parsed: Option<MtdKey>,
) -> bool {
    match parsed {
        None => {
            cx.report(Code::UnknownMtdKey, key.offset, key.number, Detail::None);
            false
        }
        Some(k) if !k.repeats() && !seen.insert(k) => {
            cx.report(Code::DuplicateMtdKey, key.offset, key.number, Detail::None);
            false
        }
        Some(_) => true,
    }
}

#[cfg(test)]
mod tests {
    use super::scalar_bit;
    use crate::id::Ix;
    use crate::meta::key::MtdKey;

    #[test]
    fn scalar_bit_maps_every_scalar_key_uniquely() {
        let keys = [
            (MtdKey::Version, 0),
            (MtdKey::Id, 1),
            (MtdKey::Profile, 2),
            (MtdKey::Title, 3),
            (MtdKey::Description, 4),
            (MtdKey::QuantificationMethod, 5),
            (MtdKey::SmallMoleculeQuantificationUnit, 6),
            (MtdKey::SmallMoleculeFeatureQuantificationUnit, 7),
            (MtdKey::SmallMoleculeIdentificationReliability, 8),
        ];
        for (key, bit) in keys {
            assert_eq!(scalar_bit(key), Some(bit));
        }
        let i1 = Ix::from(core::num::NonZeroU32::MIN);
        let i2 = Ix::from(core::num::NonZeroU32::MIN.saturating_add(1));
        assert_eq!(scalar_bit(MtdKey::Uri(i1)), None);
        let mut seen = super::SeenKeys::default();
        assert!(seen.insert(MtdKey::Uri(i1)));
        assert!(!seen.insert(MtdKey::Uri(i1)));
        assert!(seen.insert(MtdKey::Uri(i2)));
        assert!(!seen.insert(MtdKey::Uri(i2)));
        let mut unordered = super::SeenKeys::default();
        assert!(unordered.insert(MtdKey::Uri(i2)));
        assert!(unordered.insert(MtdKey::Uri(i1)));
        assert!(!unordered.insert(MtdKey::Uri(i2)));
        assert!(!unordered.insert(MtdKey::Uri(i1)));
    }
}
