//! Writing TSV: [`write()`], [`to_string`], and [`to_canonical_string`].
//!
//! A model built in code is written in canonical form: metadata in
//! field-reference order (grouped by element), a blank line between
//! sections, `\n` line endings, parameters as `[label, accession, name,
//! value]`, and table columns in header order.
//!
//! A model read from a file carries a [`SourceLayout`](crate::SourceLayout): the order of the
//! source lines, their endings, blank and comment lines, and the original
//! text of every line whose canonical form differs. The writer reproduces
//! that layout, so `write(read(f)) == f` byte for byte. A line whose model
//! content was changed after reading no longer matches its recorded
//! fingerprint and is written in canonical form instead; content added
//! after reading is written canonically next to its section.
//!
//! ```
//! let input = "MTD\tmzTab-version\t2.1.0-M\nMTD\tmzTab-ID\tEX-1\n";
//! let parsed = mztab_m::parse(input);
//! assert_eq!(mztab_m::to_string(&parsed.mztab)?, input);
//!
//! let mut mztab = parsed.mztab;
//! mztab.layout = mztab_m::SourceLayout::default();
//! assert_eq!(mztab_m::to_string(&mztab)?, input);
//! # Ok::<(), mztab_m::WriteError>(())
//! ```

pub(crate) mod error;
mod layout;
pub(crate) mod line;
pub(crate) mod pending;
pub(crate) mod render;
pub(crate) mod sink;
pub(crate) mod stream;

pub use stream::{TableWriter, TsvWriter};

use alloc::string::String;
use core::fmt;

use crate::model::document::MzTab;
use error::WriteError;

const fn estimate_tsv_bytes(mztab: &MzTab<'_>) -> usize {
    let mut bytes = mztab.metadata.unknown.len().saturating_mul(48);
    if let Some(t) = &mztab.sml {
        let cols = t.header.columns.len();
        bytes = bytes
            .saturating_add(cols.saturating_mul(20))
            .saturating_add(
                t.rows
                    .len()
                    .saturating_mul(cols.saturating_mul(14).saturating_add(32)),
            );
    }
    if let Some(t) = &mztab.smf {
        let cols = t.header.columns.len();
        bytes = bytes
            .saturating_add(cols.saturating_mul(20))
            .saturating_add(
                t.rows
                    .len()
                    .saturating_mul(cols.saturating_mul(10).saturating_add(16)),
            );
    }
    if let Some(t) = &mztab.sme {
        let cols = t.header.columns.len();
        bytes = bytes
            .saturating_add(cols.saturating_mul(20))
            .saturating_add(
                t.rows
                    .len()
                    .saturating_mul(cols.saturating_mul(14).saturating_add(24)),
            );
    }
    bytes
}

/// Writes `mztab` as mzTab-M TSV, preserving its [`SourceLayout`](crate::SourceLayout).
///
/// # Errors
///
/// [`WriteError::Fmt`] if `out` fails, [`WriteError::Unwritable`] if a value
/// cannot be written so that it reads back the same.
pub fn write(mztab: &MzTab<'_>, out: &mut dyn fmt::Write) -> Result<(), WriteError> {
    layout::write_layout(mztab, out)
}

/// Writes `mztab` to a new string. See [`write()`].
///
/// # Errors
///
/// As [`write()`], except that writing to a `String` cannot fail.
pub fn to_string(mztab: &MzTab<'_>) -> Result<String, WriteError> {
    let mut out = String::with_capacity(estimate_tsv_bytes(mztab));
    layout::write_layout(mztab, &mut out)?;
    Ok(out)
}

/// Writes `mztab` in canonical TSV form to a new string without cloning
/// `mztab`. When `keep_comments` is `true`, `COM` lines from
/// [`MzTab::layout`](crate::MzTab::layout) are preserved after metadata.
///
/// # Errors
///
/// [`WriteError::Unwritable`] if a value cannot be written so that it reads
/// back the same.
pub fn to_canonical_string(mztab: &MzTab<'_>, keep_comments: bool) -> Result<String, WriteError> {
    let mut out = String::with_capacity(estimate_tsv_bytes(mztab));
    layout::write_canonical_opts(mztab, &mut out, keep_comments)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::estimate_tsv_bytes;
    use crate::model::document::MzTab;

    #[test]
    fn tsv_capacity_estimator_matches_formula() {
        assert_eq!(estimate_tsv_bytes(&MzTab::default()), 0);
        let parsed = crate::parse(
            "MTD\tunknown_k\tv\nSMH\tSML_ID\tchemical_name\nSML\t1\ta\nSFH\tSMF_ID\nSMF\t1\nSEH\tSME_ID\nSME\t1\n",
        );
        assert_eq!(
            estimate_tsv_bytes(&parsed.mztab),
            48 + (40 + 60) + (20 + 26) + (20 + 38)
        );
    }
}
