//! Shared row-checking helpers and header column-position caches.

use alloc::vec::Vec;

use crate::diag::code::Code;
use crate::diag::finding::Detail;
use crate::diag::severity::Severity;
use crate::model::List;
use crate::model::table::{Column, Header};
use crate::validate::label;
use crate::validate::patterns::is_adduct;
use crate::validate::report::{Report, Site};
use crate::value::cell::Cell;
use crate::value::decimal::Decimal;
use crate::value::text::Text;
use crate::vocab::section::TableSection;

/// Header position of each stable column, indexed by enum discriminant.
/// Absent columns hold `header.columns.len()`.
pub(super) struct StableCols<const N: usize> {
    pos: [usize; N],
    end: usize,
}

impl<const N: usize> StableCols<N> {
    pub(super) fn of<S: Copy>(header: &Header<'_, S>, index: impl Fn(S) -> usize) -> Self {
        let end = header.columns.len();
        let mut pos = [end; N];
        // Reverse scan lets the first (leftmost) occurrence overwrite later duplicates.
        for (i, column) in header.columns.iter().enumerate().rev() {
            if let Column::Stable(c) = column
                && let Some(slot) = pos.get_mut(index(*c))
            {
                *slot = i;
            }
        }
        Self { pos, end }
    }

    pub(super) fn at(&self, index: usize) -> usize {
        self.pos.get(index).copied().unwrap_or(self.end)
    }
}

/// The header position of each non-stable column kind, to locate row cells.
pub(super) struct Positions {
    pub(super) numbers: Vec<usize>,
    pub(super) opt: Vec<usize>,
}

impl Positions {
    pub(super) fn of<S>(header: &Header<'_, S>) -> Self {
        let mut numbers = Vec::new();
        let mut opt = Vec::new();
        for (i, column) in header.columns.iter().enumerate() {
            match column {
                Column::Abundance(_) | Column::IdConfidence(_) => numbers.push(i),
                Column::Opt(_) => opt.push(i),
                Column::Stable(_) | Column::Unknown(_) => {}
            }
        }
        Self { numbers, opt }
    }
}

/// The header position of a stable column, if present.
pub(in crate::validate) fn position<S: PartialEq>(
    header: &Header<'_, S>,
    column: &S,
) -> Option<usize> {
    header
        .columns
        .iter()
        .position(|c| matches!(c, Column::Stable(x) if x == column))
}

/// Per-row reporting context using precomputed column indices.
pub(super) struct Rows<'r, 'm, 'a> {
    pub(super) report: &'r mut Report<'m, 'a>,
    pub(super) section: TableSection,
    pub(super) header_len: usize,
    pub(super) row: usize,
}

impl Rows<'_, '_, '_> {
    pub(super) fn add(&mut self, code: Code, col: usize, detail: Detail) {
        self.report
            .add(code, Site::Cell(self.section, self.row, col), detail);
    }

    /// `null` in a column that is not nullable (and present in the header).
    pub(super) fn not_null<T>(&mut self, cell: &Cell<'_, T>, col: usize, severity: Severity) {
        if cell.is_null() && col < self.header_len {
            let site = Site::Cell(self.section, self.row, col);
            self.report
                .add_at(Code::NullValue, severity, site, Detail::None);
        }
    }

    fn add_parse_invalid(&mut self, col: usize) {
        self.report
            .add_parse_invalid(Site::Cell(self.section, self.row, col), Detail::None);
    }

    /// A value that failed to type.
    pub(super) fn valid<T>(&mut self, cell: &Cell<'_, T>, col: usize) {
        if cell.invalid().is_some() {
            self.add_parse_invalid(col);
        }
    }

    pub(super) fn valid_list<T>(&mut self, cell: &Cell<'_, List<'_, T>>, col: usize) {
        let items_invalid = cell
            .value()
            .is_some_and(|items| items.iter().any(|i| i.invalid().is_some()));
        if cell.invalid().is_some() || items_invalid {
            self.add_parse_invalid(col);
        }
    }

    pub(super) fn number(&mut self, cell: &Cell<'_, Decimal<'_>>, col: usize) {
        if bad_decimal(cell) {
            self.add_parse_invalid(col);
        }
    }

    pub(super) fn positive_mz(&mut self, cell: &Cell<'_, Decimal<'_>>, col: usize) {
        self.number(cell, col);
        if let Some(d) = cell.value()
            && d.kind().is_conforming()
            && !d.is_strictly_positive()
        {
            self.add(Code::MassToCharge, col, Detail::None);
        }
    }

    pub(super) fn charge(&mut self, cell: &Cell<'_, i32>, col: usize) {
        self.valid(cell, col);
        if cell.value() == Some(&0) {
            self.add(Code::ChargeZero, col, Detail::None);
        }
    }

    pub(super) fn decimal_list(&mut self, cell: &Cell<'_, List<'_, Decimal<'_>>>, col: usize) {
        let bad_item = cell
            .value()
            .is_some_and(|items| items.iter().any(bad_decimal));
        if cell.invalid().is_some() || bad_item {
            self.add_parse_invalid(col);
        }
    }

    pub(super) fn numbers(&mut self, cells: &[Cell<'_, Decimal<'_>>], positions: &[usize]) {
        for (cell, &at) in cells.iter().zip(positions) {
            if bad_decimal(cell) {
                self.add_parse_invalid(at);
            }
        }
    }

    pub(super) fn opts(&mut self, cells: &[Cell<'_, Text<'_>>], positions: &[usize]) {
        for (cell, &at) in cells.iter().zip(positions) {
            if cell.invalid().is_some() {
                self.add_parse_invalid(at);
            }
        }
    }

    pub(super) fn adduct(&mut self, cell: &Cell<'_, Text<'_>>, col: usize) {
        if cell.value().is_some_and(|t| !is_adduct(t.as_str())) {
            self.add(Code::AdductIon, col, Detail::None);
        }
    }
}

/// Cache-local sorted unique set backed by a contiguous `Vec`.
pub(super) struct SortedSet<T>(Vec<T>);

impl<T> Default for SortedSet<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<T: Ord> FromIterator<T> for SortedSet<T> {
    fn from_iter<I: IntoIterator<Item = T>>(iter: I) -> Self {
        let mut items: Vec<T> = iter.into_iter().collect();
        items.sort_unstable();
        items.dedup();
        Self(items)
    }
}

impl<T: Ord> SortedSet<T> {
    pub(super) fn contains(&self, value: &T) -> bool {
        self.0.binary_search(value).is_ok()
    }
}

/// Duplicate row ids, reported in ascending source row order.
pub(super) fn duplicates<'c, I: Ord + Copy + core::fmt::Display + 'c>(
    report: &mut Report<'_, '_>,
    section: TableSection,
    column: usize,
    ids: impl Iterator<Item = &'c Cell<'c, I>>,
) {
    let mut entries: Vec<(I, usize)> = ids
        .enumerate()
        .filter_map(|(row, cell)| cell.value().copied().map(|id| (id, row)))
        .collect();
    if entries.len() < 2 {
        return;
    }
    // Stable sort keeps equal ids in ascending source row order so the first
    // occurrence of each id precedes every duplicate.
    entries.sort_by_key(|&(id, _)| id);
    let mut dup_rows: Vec<(usize, I)> = entries
        .windows(2)
        .filter_map(|pair| match pair {
            [(prev_id, _), (curr_id, row)] if prev_id == curr_id => Some((*row, *curr_id)),
            _ => None,
        })
        .collect();
    if dup_rows.is_empty() {
        return;
    }
    dup_rows.sort_unstable_by_key(|&(row, _)| row);
    for (row, id) in dup_rows {
        report.add(
            Code::DuplicateRowId,
            Site::Cell(section, row, column),
            label(id),
        );
    }
}

/// The ids a list cell names, without intermediate allocation.
pub(super) fn refs<'a, I: Copy + 'a>(
    cell: &'a Cell<'a, List<'a, I>>,
) -> impl Iterator<Item = I> + 'a {
    cell.value()
        .into_iter()
        .flatten()
        .filter_map(|c| c.value().copied())
}

fn bad_decimal(cell: &Cell<'_, Decimal<'_>>) -> bool {
    cell.invalid().is_some() || cell.value().is_some_and(|d| !d.kind().is_conforming())
}

#[cfg(test)]
mod tests {
    use alloc::string::{String, ToString as _};
    use alloc::vec::Vec;

    use crate::diag::code::Code;

    #[test]
    fn duplicate_row_ids_report_in_source_order_past_two_rows() {
        let doc = "MTD\tmzTab-version\t2.1.0-M\nMTD\tmzTab-ID\tDUP\nMTD\tmzTab-profile\tM+S\n\
                   SMH\tSML_ID\nSML\t1\nSML\t2\nSML\t1\nSML\t2\n";
        let findings = crate::validate::structure(
            &crate::parse(doc).mztab,
            &crate::validate::Config::default(),
        );
        let dup_locs: Vec<String> = findings
            .iter()
            .filter(|f| f.code == Code::DuplicateRowId)
            .map(|f| f.location.to_string())
            .collect();
        assert_eq!(dup_locs.len(), 2);
        assert!(dup_locs.first().is_some_and(|s| s.starts_with("line 7,")));
        assert!(dup_locs.get(1).is_some_and(|s| s.starts_with("line 8,")));
    }
}
