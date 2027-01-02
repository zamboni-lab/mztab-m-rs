//! Model item resolution, precomputed header slots, and single-line text formatting.

use alloc::vec::Vec;
use core::fmt;
use core::ops::Range;

use super::error::WriteError;
use super::line::{StableLabel, extra_line, header_line, metadata_line, row_line, unknown_line};
use super::render::RenderRow;
use super::sink::Out;
use crate::meta::key::MtdKey;
use crate::model::document::MzTab;
use crate::model::layout::{ExtraLine, LineContent};
use crate::model::meta_value::ValueRef;
use crate::model::table::{SmeColumn, SmfColumn, SmlColumn, Table};
use crate::tsv::table::{Slot, slots};
use crate::value::text::Raw;
use crate::vocab::section::TableSection;

/// Header slots computed once per table rather than once per row.
pub(crate) struct TableSlots {
    sml: Option<Vec<Slot<SmlColumn>>>,
    smf: Option<Vec<Slot<SmfColumn>>>,
    sme: Option<Vec<Slot<SmeColumn>>>,
}

impl TableSlots {
    pub(crate) fn of(mztab: &MzTab<'_>) -> Self {
        Self {
            sml: mztab.sml.as_ref().map(|t| slots(&t.header)),
            smf: mztab.smf.as_ref().map(|t| slots(&t.header)),
            sme: mztab.sme.as_ref().map(|t| slots(&t.header)),
        }
    }
}

/// What a layout line refers to, resolved against the model.
pub(super) enum Item<'r, 'a> {
    Metadata(MtdKey, ValueRef<'r, 'a>),
    Unknown(&'r (Raw<'a>, Raw<'a>)),
    Header(TableSection),
    Row(TableSection, usize),
    Extra(&'r ExtraLine<'a>),
}

/// The model's lines, consumed as the layout refers to them.
pub(super) struct Pending<'r, 'a> {
    mztab: &'r MzTab<'a>,
    pub(super) entries: Vec<(MtdKey, ValueRef<'r, 'a>)>,
    /// Strictly sorted `(key, index range)` runs coalesced from `entries`.
    by_key: Vec<(MtdKey, Range<usize>)>,
    pub(super) used: Vec<bool>,
    pub(super) unknown: usize,
    pub(super) headers: [bool; 3],
    pub(super) rows: [usize; 3],
}

impl<'r, 'a> Pending<'r, 'a> {
    pub(super) fn new(mztab: &'r MzTab<'a>) -> Self {
        let entries = mztab.metadata.entries();
        let mut by_key = Vec::<(MtdKey, Range<usize>)>::with_capacity(entries.len());
        for (i, (key, _)) in entries.iter().enumerate() {
            if let Some((last_key, range)) = by_key.last_mut()
                && last_key == key
            {
                range.end = i + 1;
            } else {
                by_key.push((*key, i..(i + 1)));
            }
        }
        let used = alloc::vec![false; entries.len()];
        Self {
            mztab,
            entries,
            by_key,
            used,
            unknown: 0,
            headers: [false; 3],
            rows: [0; 3],
        }
    }

    pub(super) fn row_count(&self, section: TableSection) -> usize {
        row_count(self.mztab, section)
    }

    /// The model item a layout line refers to, if it still exists.
    pub(super) fn take(&mut self, content: &'r LineContent<'a>) -> Option<Item<'r, 'a>> {
        match content {
            LineContent::Metadata(key) => {
                let idx = self.by_key.binary_search_by_key(key, |(k, _)| *k).ok()?;
                let (_, range) = self.by_key.get_mut(idx)?;
                let at = range.next()?;
                *self.used.get_mut(at)? = true;
                let (key, value) = *self.entries.get(at)?;
                Some(Item::Metadata(key, value))
            }
            LineContent::UnknownMetadata => {
                let entry = self.mztab.metadata.unknown.get(self.unknown)?;
                self.unknown += 1;
                Some(Item::Unknown(entry))
            }
            LineContent::Header(section) => {
                let table = TableSection::from_section(*section)?;
                if !has_table(self.mztab, table) {
                    return None;
                }
                let seen = table.pick_mut(&mut self.headers);
                if *seen {
                    return None;
                }
                *seen = true;
                Some(Item::Header(table))
            }
            LineContent::Row(section) => {
                let table = TableSection::from_section(*section)?;
                if !*table.pick(&self.headers) {
                    return None;
                }
                let rows = self.row_count(table);
                let written = table.pick_mut(&mut self.rows);
                let n = *written;
                if n >= rows {
                    return None;
                }
                *written += 1;
                Some(Item::Row(table, n))
            }
            LineContent::Extra(line) => Some(Item::Extra(line)),
        }
    }
}

pub(super) fn row_count(mztab: &MzTab<'_>, section: TableSection) -> usize {
    match section {
        TableSection::Sml => mztab.sml.as_ref().map_or(0, |t| t.rows.len()),
        TableSection::Smf => mztab.smf.as_ref().map_or(0, |t| t.rows.len()),
        TableSection::Sme => mztab.sme.as_ref().map_or(0, |t| t.rows.len()),
    }
}

pub(super) const fn has_table(mztab: &MzTab<'_>, section: TableSection) -> bool {
    match section {
        TableSection::Sml => mztab.sml.is_some(),
        TableSection::Smf => mztab.smf.is_some(),
        TableSection::Sme => mztab.sme.is_some(),
    }
}

/// Writes one item's line (no line ending).
pub(super) fn item_line<W: fmt::Write + ?Sized>(
    out: &mut Out<'_, W>,
    mztab: &MzTab<'_>,
    table_slots: &TableSlots,
    item: &Item<'_, '_>,
) -> Result<(), WriteError> {
    match item {
        Item::Metadata(key, value) => metadata_line(out, *key, *value),
        Item::Unknown((key, value)) => unknown_line(out, key, value),
        Item::Header(section) => match section {
            TableSection::Sml => table_header(out, *section, mztab.sml.as_ref()),
            TableSection::Smf => table_header(out, *section, mztab.smf.as_ref()),
            TableSection::Sme => table_header(out, *section, mztab.sme.as_ref()),
        },
        Item::Row(section, n) => match section {
            TableSection::Sml => table_row(
                out,
                *section,
                mztab.sml.as_ref(),
                table_slots.sml.as_deref().unwrap_or_default(),
                *n,
            ),
            TableSection::Smf => table_row(
                out,
                *section,
                mztab.smf.as_ref(),
                table_slots.smf.as_deref().unwrap_or_default(),
                *n,
            ),
            TableSection::Sme => table_row(
                out,
                *section,
                mztab.sme.as_ref(),
                table_slots.sme.as_deref().unwrap_or_default(),
                *n,
            ),
        },
        Item::Extra(line) => extra_line(out, line),
    }
}

fn table_header<W: fmt::Write + ?Sized, S: StableLabel, R>(
    out: &mut Out<'_, W>,
    section: TableSection,
    table: Option<&Table<'_, S, R>>,
) -> Result<(), WriteError> {
    table.map_or(Ok(()), |t| header_line(out, section, &t.header))
}

fn table_row<'a, W: fmt::Write + ?Sized, R: RenderRow<'a>>(
    out: &mut Out<'_, W>,
    section: TableSection,
    table: Option<&Table<'a, R::Column, R>>,
    row_slots: &[Slot<R::Column>],
    n: usize,
) -> Result<(), WriteError>
where
    R::Column: Copy,
{
    table
        .and_then(|t| t.rows.get(n))
        .map_or(Ok(()), |row| row_line(out, section, row_slots, row))
}

/// Streams a table's canonical header line into `out`, returning `false` if
/// the table is absent or formatting fails.
pub(crate) fn write_header_to<W: fmt::Write + ?Sized>(
    mztab: &MzTab<'_>,
    section: TableSection,
    out: &mut W,
) -> bool {
    let mut writer = Out::new(out);
    let res = match section {
        TableSection::Sml => match mztab.sml.as_ref() {
            Some(t) => header_line(&mut writer, section, &t.header),
            None => return false,
        },
        TableSection::Smf => match mztab.smf.as_ref() {
            Some(t) => header_line(&mut writer, section, &t.header),
            None => return false,
        },
        TableSection::Sme => match mztab.sme.as_ref() {
            Some(t) => header_line(&mut writer, section, &t.header),
            None => return false,
        },
    };
    res.is_ok()
}

/// Streams a row's canonical TSV line into `out` using precomputed `slots`,
/// returning `false` if the table or row is absent or formatting fails.
pub(crate) fn write_row_to<W: fmt::Write + ?Sized>(
    mztab: &MzTab<'_>,
    table_slots: &TableSlots,
    section: TableSection,
    row: usize,
    out: &mut W,
) -> bool {
    let mut writer = Out::new(out);
    let res = match section {
        TableSection::Sml => match mztab.sml.as_ref().and_then(|t| t.rows.get(row)) {
            Some(r) => row_line(
                &mut writer,
                section,
                table_slots.sml.as_deref().unwrap_or_default(),
                r,
            ),
            None => return false,
        },
        TableSection::Smf => match mztab.smf.as_ref().and_then(|t| t.rows.get(row)) {
            Some(r) => row_line(
                &mut writer,
                section,
                table_slots.smf.as_deref().unwrap_or_default(),
                r,
            ),
            None => return false,
        },
        TableSection::Sme => match mztab.sme.as_ref().and_then(|t| t.rows.get(row)) {
            Some(r) => row_line(
                &mut writer,
                section,
                table_slots.sme.as_deref().unwrap_or_default(),
                r,
            ),
            None => return false,
        },
    };
    res.is_ok()
}

#[cfg(test)]
mod tests {
    #[cfg(target_arch = "wasm32")]
    use wasm_bindgen_test::wasm_bindgen_test as test;

    use super::{TableSlots, write_header_to, write_row_to};
    use crate::model::document::MzTab;
    use crate::parse;
    use crate::vocab::section::TableSection;
    use alloc::string::String;

    #[test]
    fn absent_header_and_row_write_return_false() {
        let empty = MzTab::default();
        let empty_slots = TableSlots::of(&empty);
        let mut buf = String::new();
        for section in TableSection::ALL {
            assert!(!write_header_to(&empty, section, &mut buf), "no header");
            assert!(
                !write_row_to(&empty, &empty_slots, section, 0, &mut buf),
                "no table row"
            );
        }
        let with_tables = parse("SMH\tSML_ID\nSFH\tSMF_ID\nSEH\tSME_ID\n").mztab;
        let slots = TableSlots::of(&with_tables);
        for section in TableSection::ALL {
            assert!(
                !write_row_to(&with_tables, &slots, section, 0, &mut buf),
                "no row at index 0"
            );
        }
        let with_rows =
            parse("SMH\tSML_ID\nSML\t1\nSFH\tSMF_ID\nSMF\t1\nSEH\tSME_ID\nSME\t1\n").mztab;
        let row_slots = TableSlots::of(&with_rows);
        for section in TableSection::ALL {
            buf.clear();
            assert!(
                write_header_to(&with_rows, section, &mut buf) && !buf.is_empty(),
                "header written for {section:?}"
            );
            buf.clear();
            assert!(
                write_row_to(&with_rows, &row_slots, section, 0, &mut buf) && !buf.is_empty(),
                "row written for {section:?}"
            );
        }
    }

    struct MetaFixture {
        txt: crate::value::cell::Cell<'static, crate::value::text::Text<'static>>,
        prm: crate::value::cell::Cell<'static, crate::param::Param<'static>>,
        pl: crate::value::cell::Cell<
            'static,
            crate::model::List<'static, crate::param::Param<'static>>,
        >,
        epl: crate::value::cell::Cell<
            'static,
            crate::model::List<'static, crate::param::ExtendedParam<'static>>,
        >,
        ix: crate::id::Ix,
    }

    impl MetaFixture {
        fn new() -> Self {
            use crate::param::Param;
            use crate::value::cell::Cell;
            use crate::value::text::Text;
            use alloc::vec;
            let prm = Cell::Value(Param::user("p", None).expect("param"));
            Self {
                txt: Cell::Value(Text::new("x").expect("text")),
                pl: Cell::Value(vec![prm.clone()]),
                epl: Cell::Value(vec![Cell::Value(Param::user("p", None).expect("p").into())]),
                prm,
                ix: crate::id::Ix::new(1).expect("ix"),
            }
        }

        fn one<T: Clone>(&self, val: &T) -> crate::id::IndexMap<crate::id::Ix, T> {
            core::iter::once((self.ix, val.clone())).collect()
        }

        fn populate_head(&self, meta: &mut crate::model::metadata::Metadata<'static>) {
            use crate::id::{ContactId, InstrumentId, PublicationId, SoftwareId};
            use crate::model::metadata::{Contact, Instrument, Software};
            use crate::value::cell::Cell;
            use crate::value::text::PartText;
            use crate::vocab::field::{PublicationItem, PublicationKind};
            use crate::vocab::profile::Profile;
            use crate::vocab::version::Version;
            use alloc::vec;

            meta.version = Some(Cell::Value(Version::V2_1_0));
            meta.id = Some(self.txt.clone());
            meta.profile = Some(Cell::Value(Profile::MSFE));
            meta.title = Some(self.txt.clone());
            meta.description = Some(self.txt.clone());
            meta.sample_processing.insert(self.ix, self.pl.clone());
            meta.instrument.insert(
                InstrumentId::new(1).expect("i"),
                Instrument {
                    name: Some(self.prm.clone()),
                    source: Some(self.prm.clone()),
                    analyzer: self.one(&self.pl),
                    detector: Some(self.prm.clone()),
                },
            );
            meta.software.insert(
                SoftwareId::new(1).expect("sw"),
                Software {
                    param: Some(self.prm.clone()),
                    setting: self.one(&self.txt),
                },
            );
            meta.publication.insert(
                PublicationId::new(1).expect("pub"),
                Cell::Value(vec![Cell::Value(PublicationItem {
                    kind: PublicationKind::Pubmed,
                    accession: PartText::new("1").expect("acc"),
                })]),
            );
            meta.contact.insert(
                ContactId::new(1).expect("c"),
                Contact {
                    name: Some(self.txt.clone()),
                    affiliation: Some(self.txt.clone()),
                    email: Some(self.txt.clone()),
                    orcid: Some(self.txt.clone()),
                },
            );
            meta.uri.insert(self.ix, self.txt.clone());
            meta.external_study_uri.insert(self.ix, self.txt.clone());
            meta.quantification_method = Some(self.prm.clone());
        }

        fn populate_study(&self, meta: &mut crate::model::metadata::Metadata<'static>) {
            use crate::id::{
                AssayId, InstrumentId, MsRunId, ProtocolId, SampleId, StudyVariableGroupId,
                StudyVariableId,
            };
            use crate::model::metadata::{Assay, MsRun, Sample, StudyVariable, StudyVariableGroup};
            use crate::value::cell::Cell;
            use crate::vocab::field::Datatype;
            use alloc::vec;

            let a1 = AssayId::new(1).expect("a");
            let r1 = MsRunId::new(1).expect("r");
            let s1 = SampleId::new(1).expect("s");
            let sv1 = StudyVariableId::new(1).expect("sv");
            meta.sample.insert(
                s1,
                Sample {
                    name: Some(self.txt.clone()),
                    species: self.one(&self.pl),
                    tissue: self.one(&self.pl),
                    cell_type: self.one(&self.pl),
                    disease: self.one(&self.pl),
                    description: Some(self.txt.clone()),
                    custom: self.one(&self.pl),
                },
            );
            meta.ms_run.insert(
                r1,
                MsRun {
                    location: Some(self.txt.clone()),
                    instrument_ref: Some(Cell::Value(InstrumentId::new(1).expect("i"))),
                    format: Some(self.prm.clone()),
                    id_format: Some(self.prm.clone()),
                    fragmentation_method: self.one(&self.pl),
                    scan_polarity: self.one(&self.pl),
                    hash: Some(self.txt.clone()),
                    hash_method: Some(self.prm.clone()),
                    parameters: Some(self.epl.clone()),
                    usi_identifier: Some(self.txt.clone()),
                },
            );
            meta.assay.insert(
                a1,
                Assay {
                    name: Some(self.txt.clone()),
                    custom: self.one(&self.pl),
                    external_uri: Some(self.txt.clone()),
                    sample_ref: Some(Cell::Value(s1)),
                    ms_run_ref: Some(Cell::Value(vec![Cell::Value(r1)])),
                    protocol_refs: Some(Cell::Value(vec![Cell::Value(
                        ProtocolId::new(1).expect("pr"),
                    )])),
                    parameters: Some(self.epl.clone()),
                },
            );
            meta.study_variable.insert(
                sv1,
                StudyVariable {
                    name: Some(self.txt.clone()),
                    assay_refs: Some(Cell::Value(vec![Cell::Value(a1)])),
                    ms_run_refs: Some(Cell::Value(vec![Cell::Value(r1)])),
                    description: Some(self.txt.clone()),
                    average_function: Some(self.prm.clone()),
                    variation_function: Some(self.prm.clone()),
                    factors: Some(self.pl.clone()),
                },
            );
            meta.study_variable_group.insert(
                StudyVariableGroupId::new(1).expect("svg"),
                StudyVariableGroup {
                    param: Some(self.prm.clone()),
                    description: Some(self.txt.clone()),
                    type_: Some(self.prm.clone()),
                    datatype: Some(Cell::Value(Datatype::Decimal)),
                    unit: Some(self.prm.clone()),
                    study_variable_refs: Some(Cell::Value(vec![Cell::Value(sv1)])),
                },
            );
        }

        fn populate_tail(&self, meta: &mut crate::model::metadata::Metadata<'static>) {
            use crate::id::{CvId, DatabaseId, IdConfidenceMeasureId, ProtocolId};
            use crate::model::colunit::ColUnit;
            use crate::model::metadata::{Cv, Database, Protocol};
            use crate::param::Param;
            use crate::value::cell::Cell;
            use crate::value::text::Text;
            use alloc::vec;

            let cu = || {
                Cell::Value(ColUnit {
                    column: Text::new("c").expect("col"),
                    param: Param::user("u", None).expect("unit"),
                })
            };
            meta.protocol.insert(
                ProtocolId::new(1).expect("pr"),
                Protocol {
                    name: Some(self.txt.clone()),
                    type_: Some(self.prm.clone()),
                    description: Some(self.txt.clone()),
                    parameters: Some(self.epl.clone()),
                },
            );
            meta.custom.insert(self.ix, self.pl.clone());
            meta.cv.insert(
                CvId::new(1).expect("cv"),
                Cv {
                    label: Some(self.txt.clone()),
                    full_name: Some(self.txt.clone()),
                    version: Some(self.txt.clone()),
                    uri: Some(self.txt.clone()),
                },
            );
            meta.database.insert(
                DatabaseId::new(1).expect("db"),
                Database {
                    param: Some(self.prm.clone()),
                    prefix: Some(self.txt.clone()),
                    version: Some(self.txt.clone()),
                    uri: Some(self.txt.clone()),
                },
            );
            meta.derivatization_agent.insert(self.ix, self.pl.clone());
            meta.small_molecule_quantification_unit = Some(self.prm.clone());
            meta.small_molecule_feature_quantification_unit = Some(self.prm.clone());
            meta.small_molecule_identification_reliability = Some(self.prm.clone());
            meta.id_confidence_measure
                .insert(IdConfidenceMeasureId::new(1).expect("icm"), self.pl.clone());
            meta.colunit_small_molecule = vec![cu(), cu()];
            meta.colunit_small_molecule_feature = vec![cu(), cu()];
            meta.colunit_small_molecule_evidence = vec![cu(), cu()];
        }
    }

    #[test]
    fn pending_by_key_is_strictly_sorted_across_all_metadata_keys() {
        use super::Pending;

        let fixture = MetaFixture::new();
        let mut mztab = MzTab::default();
        fixture.populate_head(&mut mztab.metadata);
        fixture.populate_study(&mut mztab.metadata);
        fixture.populate_tail(&mut mztab.metadata);

        let pending = Pending::new(&mztab);
        assert!(
            pending
                .by_key
                .windows(2)
                .all(|pair| matches!(pair, [(left, _), (right, _)] if left < right)),
            "Pending::by_key must be strictly sorted"
        );
        assert_eq!(pending.by_key.len() + 3, pending.entries.len());
    }
}
