//! Line-level formatting for metadata, headers, table rows, and extra lines.

use core::fmt;

use super::error::WriteError;
use super::render::{Render, RenderRow, render_element_id, render_value};
use super::sink::Out;
use crate::meta::key::MtdKey;
use crate::model::layout::ExtraLine;
use crate::model::meta_value::ValueRef;
use crate::model::table::{
    AbundanceColumn, Column, Header, OptTarget, SmeColumn, SmfColumn, SmlColumn,
};
use crate::tsv::table::Slot;
use crate::value::NULL;
use crate::value::text::Raw;
use crate::vocab::section::TableSection;

/// Static label accessor for stable table columns.
pub(super) trait StableLabel: Copy {
    fn stable_label(self) -> &'static str;
}

impl StableLabel for SmlColumn {
    fn stable_label(self) -> &'static str {
        self.label()
    }
}

impl StableLabel for SmfColumn {
    fn stable_label(self) -> &'static str {
        self.label()
    }
}

impl StableLabel for SmeColumn {
    fn stable_label(self) -> &'static str {
        self.label()
    }
}

/// Writes `MTD\tkey\tvalue` (no line ending).
pub(crate) fn metadata_line<W: fmt::Write + ?Sized>(
    out: &mut Out<'_, W>,
    key: MtdKey,
    value: ValueRef<'_, '_>,
) -> Result<(), WriteError> {
    out.str("MTD\t")?;
    key.write_to(out, Out::str, Out::u32)?;
    out.str("\t")?;
    render_value(value, out)
}

/// Writes an unknown metadata line (no line ending).
pub(crate) fn unknown_line<W: fmt::Write + ?Sized>(
    out: &mut Out<'_, W>,
    key: &Raw<'_>,
    value: &Raw<'_>,
) -> Result<(), WriteError> {
    out.str("MTD\t")?;
    out.checked(key.as_str())?;
    out.str("\t")?;
    out.checked(value.as_str())
}

/// Writes a header line (no line ending).
pub(super) fn header_line<W: fmt::Write + ?Sized, S: StableLabel>(
    out: &mut Out<'_, W>,
    section: TableSection,
    header: &Header<'_, S>,
) -> Result<(), WriteError> {
    out.str(section.header_prefix())?;
    for column in &header.columns {
        out.str("\t")?;
        match column {
            Column::Stable(stable) => out.str(stable.stable_label())?,
            Column::Abundance(abundance) => match abundance {
                AbundanceColumn::Assay(id) => {
                    out.str("abundance_")?;
                    render_element_id(out, "assay", id.get())?;
                }
                AbundanceColumn::StudyVariable(id) => {
                    out.str("abundance_")?;
                    render_element_id(out, "study_variable", id.get())?;
                }
                AbundanceColumn::VariationStudyVariable(id) => {
                    out.str("abundance_variation_")?;
                    render_element_id(out, "study_variable", id.get())?;
                }
            },
            Column::IdConfidence(id) => {
                render_element_id(out, "id_confidence_measure", id.get())?;
            }
            Column::Opt(opt) => {
                out.str("opt_")?;
                match opt.target {
                    OptTarget::Global => out.str("global")?,
                    OptTarget::Assay(id) => render_element_id(out, "assay", id.get())?,
                    OptTarget::StudyVariable(id) => {
                        render_element_id(out, "study_variable", id.get())?;
                    }
                    OptTarget::MsRun(id) => render_element_id(out, "ms_run", id.get())?,
                }
                out.str("_")?;
                out.str(opt.name.as_str())?;
            }
            Column::Unknown(raw) => out.checked(raw.as_str())?,
        }
    }
    Ok(())
}

/// Writes a row line (no line ending). Cells missing from a short row are
/// written as `null`.
pub(crate) fn row_line<'a, W: fmt::Write + ?Sized, R: RenderRow<'a>>(
    out: &mut Out<'_, W>,
    section: TableSection,
    slots: &[Slot<R::Column>],
    row: &R,
) -> Result<(), WriteError> {
    out.str(section.row_prefix())?;
    let (mut number, mut opt, mut unknown) = (0, 0, 0);
    for slot in slots {
        out.str("\t")?;
        match slot {
            Slot::Stable(column) => row.render_stable(*column, out)?,
            Slot::Number => {
                render_nth(out, row.numbers_ref(), number)?;
                number += 1;
            }
            Slot::Opt => {
                render_nth(out, row.opt_ref(), opt)?;
                opt += 1;
            }
            Slot::Unknown => {
                render_nth(out, row.unknown_ref(), unknown)?;
                unknown += 1;
            }
        }
    }
    for extra in row.extra_ref() {
        out.str("\t")?;
        out.checked(extra.as_str())?;
    }
    Ok(())
}

fn render_nth<W: fmt::Write + ?Sized, T: Render>(
    out: &mut Out<'_, W>,
    cells: &[T],
    n: usize,
) -> Result<(), WriteError> {
    match cells.get(n) {
        Some(cell) => cell.render(out),
        None => out.str(NULL),
    }
}

/// Writes an extra line (no line ending), checking it reads back as one.
pub(super) fn extra_line<W: fmt::Write + ?Sized>(
    out: &mut Out<'_, W>,
    line: &ExtraLine<'_>,
) -> Result<(), WriteError> {
    let (text, bad_reason) = match line {
        ExtraLine::Blank(raw) => (
            raw.as_str(),
            (!raw.as_str().bytes().all(|b| b == b' ' || b == b'\t'))
                .then_some("a blank line with text, or a comment without `COM`"),
        ),
        ExtraLine::Comment(raw) => (
            raw.as_str(),
            (raw.as_str().split('\t').next() != Some("COM"))
                .then_some("a blank line with text, or a comment without `COM`"),
        ),
        ExtraLine::Unrecognized(raw) => (
            raw.as_str(),
            (raw.as_str().bytes().all(|b| b == b' ' || b == b'\t')
                || raw.as_str().split('\t').next() == Some("COM"))
            .then_some("an unrecognized line that reads back as blank or comment"),
        ),
    };
    if let Some(reason) = bad_reason {
        return Err(out.fail(reason));
    }
    if text.contains('\n') {
        return Err(out.fail("raw text with a tab or line break"));
    }
    out.str(text)
}
