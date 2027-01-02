//! Value and table-row rendering traits for TSV output.

use alloc::vec::Vec;
use core::fmt;

use super::error::WriteError;
use super::sink::Out;
use crate::id::{AssayId, InstrumentId, MsRunId, ProtocolId, SampleId, StudyVariableId};
use crate::model::colunit::{ColUnit, SpectraRef};
use crate::model::meta_value::ValueRef;
use crate::model::rows::{SmeRow, SmfRow, SmlRow};
use crate::model::table::{SmeColumn, SmeId, SmfColumn, SmfId, SmlColumn, SmlId};
use crate::param::text::ParamText;
use crate::param::{ExtendedParam, Param};
use crate::value::NULL;
use crate::value::ascii::needs_param_quotes;
use crate::value::cell::Cell;
use crate::value::decimal::Decimal;
use crate::value::text::{Raw, Text};
use crate::vocab::field::{AmbiguityCode, Datatype, PublicationItem};
use crate::vocab::profile::Profile;
use crate::vocab::version::Version;

/// A value that can be written as (part of) a cell.
pub(super) trait Render {
    /// Whether a list of these splits like a parameter list.
    const BRACKETS: bool = false;

    fn render<W: fmt::Write + ?Sized>(&self, out: &mut Out<'_, W>) -> Result<(), WriteError>;
}

/// Writes an `element[n]` identifier directly without `core::fmt`.
pub(super) fn render_element_id<W: fmt::Write + ?Sized>(
    out: &mut Out<'_, W>,
    element: &str,
    id: u32,
) -> Result<(), WriteError> {
    out.str(element)?;
    out.str("[")?;
    out.u32(id)?;
    out.str("]")
}

fn render_param_str<W: fmt::Write + ?Sized>(
    text: &str,
    out: &mut Out<'_, W>,
) -> Result<(), WriteError> {
    if needs_param_quotes(text) {
        out.str("\"")?;
        out.str(text)?;
        out.str("\"")
    } else {
        out.str(text)
    }
}

fn render_param_head<W: fmt::Write + ?Sized>(
    param: &Param<'_>,
    out: &mut Out<'_, W>,
) -> Result<(), WriteError> {
    match param {
        Param::Cv {
            label,
            accession,
            name,
            ..
        } => {
            out.str("[")?;
            label.render(out)?;
            out.str(", ")?;
            render_param_str(accession.as_str(), out)?;
            out.str(", ")?;
            name.render(out)?;
        }
        Param::User { name, .. } => {
            out.str("[, , ")?;
            name.render(out)?;
        }
    }
    out.str(", ")
}

impl Render for Version {
    fn render<W: fmt::Write + ?Sized>(&self, out: &mut Out<'_, W>) -> Result<(), WriteError> {
        out.u32(u32::from(self.major))?;
        out.str(".")?;
        out.u32(u32::from(self.minor))?;
        out.str(".")?;
        out.u32(u32::from(self.patch))?;
        out.str("-M")
    }
}

impl Render for AmbiguityCode {
    fn render<W: fmt::Write + ?Sized>(&self, out: &mut Out<'_, W>) -> Result<(), WriteError> {
        out.str(self.as_str())
    }
}

impl Render for u32 {
    fn render<W: fmt::Write + ?Sized>(&self, out: &mut Out<'_, W>) -> Result<(), WriteError> {
        out.u32(*self)
    }
}

impl Render for i32 {
    fn render<W: fmt::Write + ?Sized>(&self, out: &mut Out<'_, W>) -> Result<(), WriteError> {
        out.i32(*self)
    }
}

macro_rules! render_row_id {
    ($($ty:ty),+ $(,)?) => {$(
        impl Render for $ty {
            fn render<W: fmt::Write + ?Sized>(&self, out: &mut Out<'_, W>) -> Result<(), WriteError> {
                out.u32(self.0)
            }
        }
    )+};
}

render_row_id! { SmlId, SmfId, SmeId }

macro_rules! render_element_ids {
    ($($ty:ty),+ $(,)?) => {$(
        impl Render for $ty {
            fn render<W: fmt::Write + ?Sized>(&self, out: &mut Out<'_, W>) -> Result<(), WriteError> {
                render_element_id(out, Self::ELEMENT, self.get())
            }
        }
    )+};
}

render_element_ids! { AssayId, InstrumentId, MsRunId, ProtocolId, SampleId, StudyVariableId }

macro_rules! render_as_str {
    ($($ty:ty),+ $(,)?) => {$(
        impl Render for $ty {
            fn render<W: fmt::Write + ?Sized>(&self, out: &mut Out<'_, W>) -> Result<(), WriteError> {
                out.str(self.as_str())
            }
        }
    )+};
}

render_as_str! { Decimal<'_>, Profile, Datatype }

impl Render for ParamText<'_> {
    fn render<W: fmt::Write + ?Sized>(&self, out: &mut Out<'_, W>) -> Result<(), WriteError> {
        render_param_str(self.as_str(), out)
    }
}

impl Render for Param<'_> {
    const BRACKETS: bool = true;

    fn render<W: fmt::Write + ?Sized>(&self, out: &mut Out<'_, W>) -> Result<(), WriteError> {
        render_param_head(self, out)?;
        if let Some(value) = self.value() {
            value.render(out)?;
        }
        out.str("]")
    }
}

impl Render for ExtendedParam<'_> {
    const BRACKETS: bool = true;

    fn render<W: fmt::Write + ?Sized>(&self, out: &mut Out<'_, W>) -> Result<(), WriteError> {
        match self.nested() {
            None => self.param().render(out),
            Some(nested) => {
                render_param_head(self.param(), out)?;
                nested.render(out)?;
                out.str("]")
            }
        }
    }
}

impl Render for Text<'_> {
    fn render<W: fmt::Write + ?Sized>(&self, out: &mut Out<'_, W>) -> Result<(), WriteError> {
        out.str(self.as_str())
    }
}

pub(crate) fn bad_publication_reason(item: &PublicationItem<'_>) -> Option<&'static str> {
    item.accession
        .as_str()
        .ends_with(' ')
        .then_some("a publication accession ending with a space")
}

pub(crate) fn bad_spectra_ref_reason(sr: &SpectraRef<'_>) -> Option<&'static str> {
    sr.reference
        .as_ref()
        .is_some_and(|r| crate::model::colunit::has_edge_whitespace(r.as_str()))
        .then_some("a spectrum reference with leading or trailing whitespace")
}

pub(crate) fn bad_colunit_reason(unit: &ColUnit<'_>) -> Option<&'static str> {
    let col = unit.column.as_str();
    if col.contains('=') {
        Some("a unit column name containing `=`")
    } else if col.starts_with(' ') {
        Some("a unit column name starting with a space")
    } else {
        None
    }
}

impl Render for PublicationItem<'_> {
    fn render<W: fmt::Write + ?Sized>(&self, out: &mut Out<'_, W>) -> Result<(), WriteError> {
        if let Some(reason) = bad_publication_reason(self) {
            return Err(out.fail(reason));
        }
        out.str(self.kind.as_str())?;
        out.str(":")?;
        out.str(self.accession.as_str())
    }
}

impl Render for SpectraRef<'_> {
    fn render<W: fmt::Write + ?Sized>(&self, out: &mut Out<'_, W>) -> Result<(), WriteError> {
        if let Some(reason) = bad_spectra_ref_reason(self) {
            return Err(out.fail(reason));
        }
        self.ms_run.render(out)?;
        if let Some(reference) = &self.reference {
            out.str(":")?;
            out.str(reference.as_str())?;
        }
        Ok(())
    }
}

impl Render for ColUnit<'_> {
    fn render<W: fmt::Write + ?Sized>(&self, out: &mut Out<'_, W>) -> Result<(), WriteError> {
        if let Some(reason) = bad_colunit_reason(self) {
            return Err(out.fail(reason));
        }
        self.column.render(out)?;
        out.str("=")?;
        self.param.render(out)
    }
}

impl<T: Render> Render for Cell<'_, T> {
    const BRACKETS: bool = T::BRACKETS;

    fn render<W: fmt::Write + ?Sized>(&self, out: &mut Out<'_, W>) -> Result<(), WriteError> {
        match self {
            Self::Value(value) => value.render(out),
            Self::Null => out.str(NULL),
            Self::Invalid(raw) if raw.as_str().trim_matches(' ') == NULL => {
                Err(out.fail("invalid text `null`, which reads back as null"))
            }
            Self::Invalid(raw) => raw.render(out),
        }
    }
}

impl Render for Raw<'_> {
    fn render<W: fmt::Write + ?Sized>(&self, out: &mut Out<'_, W>) -> Result<(), WriteError> {
        out.checked(self.as_str())
    }
}

/// Returns the unwritable reason if raw TSV text has a tab, line break, or line-ending `\r`.
pub(crate) fn bad_raw_reason(text: &str, ends_line: bool) -> Option<&'static str> {
    if text.contains(['\t', '\n']) {
        Some("raw text with a tab or line break")
    } else if ends_line && text.ends_with('\r') {
        Some("a line ending in `\\r`, which reads back as a CRLF ending")
    } else {
        None
    }
}

/// Returns the unwritable reason if a `Cell::Invalid` reads back as `null` or breaks TSV framing.
#[cfg(feature = "json")]
pub(crate) fn bad_invalid_reason(text: &str, ends_line: bool) -> Option<&'static str> {
    if text.trim_matches(' ') == NULL {
        Some("invalid text `null`, which reads back as null")
    } else {
        bad_raw_reason(text, ends_line)
    }
}

/// Refuses lists that cannot be written: empty, a single `null` (reads back as
/// a null cell), a single empty invalid item (reads back as invalid), or a
/// single invalid `"null"` item (reads back as `null`).
pub(crate) fn check_list_write(
    len: usize,
    first_is_null: bool,
    first_invalid: Option<&str>,
) -> Result<(), &'static str> {
    if len == 0 {
        return Err("an empty list");
    }
    if len == 1 {
        if first_is_null {
            return Err("a list of one `null`, which reads back as a null cell");
        }
        if let Some(raw) = first_invalid {
            let trimmed = raw.trim_matches(' ');
            if trimmed.is_empty() {
                return Err("a list of one empty item, which reads back as an invalid cell");
            }
            if trimmed == NULL {
                return Err("invalid text `null`, which reads back as null");
            }
        }
    }
    Ok(())
}

impl<T: Render> Render for Vec<Cell<'_, T>> {
    fn render<W: fmt::Write + ?Sized>(&self, out: &mut Out<'_, W>) -> Result<(), WriteError> {
        check_list_write(
            self.len(),
            self.first().is_some_and(Cell::is_null),
            self.first().and_then(Cell::invalid).map(Raw::as_str),
        )
        .map_err(|reason| out.fail(reason))?;
        out.with_list(T::BRACKETS, |out| {
            self.iter().enumerate().try_for_each(|(i, item)| {
                if i > 0 {
                    out.separator()?;
                }
                item.render(out)
            })
        })
    }
}

/// Writes a metadata value.
pub(super) fn render_value<W: fmt::Write + ?Sized>(
    value: ValueRef<'_, '_>,
    out: &mut Out<'_, W>,
) -> Result<(), WriteError> {
    match value {
        ValueRef::Version(c) => c.render(out),
        ValueRef::Profile(c) => c.render(out),
        ValueRef::Datatype(c) => c.render(out),
        ValueRef::Text(c) => c.render(out),
        ValueRef::Param(c) => c.render(out),
        ValueRef::ParamList(c) => c.render(out),
        ValueRef::ExtendedParamList(c) => c.render(out),
        ValueRef::Publication(c) => c.render(out),
        ValueRef::InstrumentRef(c) => c.render(out),
        ValueRef::SampleRef(c) => c.render(out),
        ValueRef::MsRunRefs(c) => c.render(out),
        ValueRef::ProtocolRefs(c) => c.render(out),
        ValueRef::AssayRefs(c) => c.render(out),
        ValueRef::StudyVariableRefs(c) => c.render(out),
        ValueRef::ColUnit(c) => c.render(out),
    }
}

/// A table row whose cells can be streamed to [`Out`].
pub(crate) trait RenderRow<'a> {
    type Column: Copy;

    fn render_stable<W: fmt::Write + ?Sized>(
        &self,
        column: Self::Column,
        out: &mut Out<'_, W>,
    ) -> Result<(), WriteError>;
    fn numbers_ref(&self) -> &[Cell<'a, Decimal<'a>>];
    fn opt_ref(&self) -> &[Cell<'a, Text<'a>>];
    fn unknown_ref(&self) -> &[Raw<'a>];
    fn extra_ref(&self) -> &[Raw<'a>];
}

macro_rules! render_row {
    ($row:ident, $col:ident, $numbers:ident, { $($variant:ident => $field:ident),+ $(,)? }) => {
        impl<'a> RenderRow<'a> for $row<'a> {
            type Column = $col;

            fn render_stable<W: fmt::Write + ?Sized>(
                &self,
                column: $col,
                out: &mut Out<'_, W>,
            ) -> Result<(), WriteError> {
                match column {
                    $($col::$variant => self.$field.render(out),)+
                }
            }

            fn numbers_ref(&self) -> &[Cell<'a, Decimal<'a>>] {
                &self.$numbers
            }

            fn opt_ref(&self) -> &[Cell<'a, Text<'a>>] {
                &self.opt
            }

            fn unknown_ref(&self) -> &[Raw<'a>] {
                &self.unknown
            }

            fn extra_ref(&self) -> &[Raw<'a>] {
                &self.extra
            }
        }
    };
}

render_row!(SmlRow, SmlColumn, abundance, {
    SmlId => sml_id,
    SmfIdRefs => smf_id_refs,
    DatabaseIdentifier => database_identifier,
    ChemicalFormula => chemical_formula,
    Smiles => smiles,
    Inchi => inchi,
    ChemicalName => chemical_name,
    Uri => uri,
    TheoreticalNeutralMass => theoretical_neutral_mass,
    AdductIons => adduct_ions,
    Reliability => reliability,
    BestIdConfidenceMeasure => best_id_confidence_measure,
    BestIdConfidenceValue => best_id_confidence_value,
});

render_row!(SmfRow, SmfColumn, abundance, {
    SmfId => smf_id,
    SmeIdRefs => sme_id_refs,
    SmeIdRefAmbiguityCode => sme_id_ref_ambiguity_code,
    AdductIon => adduct_ion,
    Isotopomer => isotopomer,
    ExpMassToCharge => exp_mass_to_charge,
    Charge => charge,
    RetentionTimeInSeconds => retention_time_in_seconds,
    RetentionTimeInSecondsStart => retention_time_in_seconds_start,
    RetentionTimeInSecondsEnd => retention_time_in_seconds_end,
});

render_row!(SmeRow, SmeColumn, id_confidence, {
    SmeId => sme_id,
    EvidenceInputId => evidence_input_id,
    DatabaseIdentifier => database_identifier,
    ChemicalFormula => chemical_formula,
    Smiles => smiles,
    Inchi => inchi,
    ChemicalName => chemical_name,
    Uri => uri,
    DerivatizedForm => derivatized_form,
    AdductIon => adduct_ion,
    ExpMassToCharge => exp_mass_to_charge,
    Charge => charge,
    TheoreticalMassToCharge => theoretical_mass_to_charge,
    SpectraRef => spectra_ref,
    IdentificationMethod => identification_method,
    MsLevel => ms_level,
    Rank => rank,
});
