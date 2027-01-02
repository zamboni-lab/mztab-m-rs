//! Parsing (`FromStr`) and formatting (`Display`) for [`MtdKey`].

use core::fmt;
use core::num::NonZeroU32;
use core::str::FromStr;

use super::MtdKey;
use crate::meta::subkey::{
    AssayKey, ContactKey, CvKey, DatabaseKey, InstrumentKey, MsRunKey, ProtocolKey, SampleKey,
    Segment, SoftwareKey, StudyVariableGroupKey, StudyVariableKey, SubKey, segment,
};
use crate::value::ascii::fmt_u32;
use crate::vocab::VocabError;

fn from_segments(first: Segment<'_>, rest: Option<Segment<'_>>) -> Option<MtdKey> {
    if let Some(scalar) = scalar_key(first, rest) {
        return Some(scalar);
    }
    let (name, Some(n)) = first else {
        return None;
    };
    if rest.is_none()
        && let Some(scalar) = bare_indexed_key(name, n)
    {
        return Some(scalar);
    }
    element_key(name, n, rest)
}

fn scalar_key(first: Segment<'_>, rest: Option<Segment<'_>>) -> Option<MtdKey> {
    match (first, rest) {
        (("mzTab", None), Some(("version", None))) => Some(MtdKey::Version),
        (("mzTab", None), Some(("ID", None))) => Some(MtdKey::Id),
        (("mzTab", None), Some(("profile", None))) => Some(MtdKey::Profile),
        (("title", None), None) => Some(MtdKey::Title),
        (("description", None), None) => Some(MtdKey::Description),
        (("quantification_method", None), None) => Some(MtdKey::QuantificationMethod),
        (("small_molecule", None), Some(("quantification_unit", None))) => {
            Some(MtdKey::SmallMoleculeQuantificationUnit)
        }
        (("small_molecule_feature", None), Some(("quantification_unit", None))) => {
            Some(MtdKey::SmallMoleculeFeatureQuantificationUnit)
        }
        (("small_molecule", None), Some(("identification_reliability", None))) => {
            Some(MtdKey::SmallMoleculeIdentificationReliability)
        }
        (("colunit", None), Some(("small_molecule", None))) => Some(MtdKey::ColunitSmallMolecule),
        (("colunit", None), Some(("small_molecule_feature", None))) => {
            Some(MtdKey::ColunitSmallMoleculeFeature)
        }
        (("colunit", None), Some(("small_molecule_evidence", None))) => {
            Some(MtdKey::ColunitSmallMoleculeEvidence)
        }
        _ => None,
    }
}

fn bare_indexed_key(name: &str, n: NonZeroU32) -> Option<MtdKey> {
    Some(match name {
        "sample_processing" => MtdKey::SampleProcessing(n.into()),
        "publication" => MtdKey::Publication(n.into()),
        "uri" => MtdKey::Uri(n.into()),
        "external_study_uri" => MtdKey::ExternalStudyUri(n.into()),
        "custom" => MtdKey::Custom(n.into()),
        "derivatization_agent" => MtdKey::DerivatizationAgent(n.into()),
        "id_confidence_measure" => MtdKey::IdConfidenceMeasure(n.into()),
        _ => return None,
    })
}

fn element_key(name: &str, n: NonZeroU32, rest: Option<Segment<'_>>) -> Option<MtdKey> {
    match name {
        "instrument" => InstrumentKey::parse(rest).map(|k| MtdKey::Instrument(n.into(), k)),
        "software" => SoftwareKey::parse(rest).map(|k| MtdKey::Software(n.into(), k)),
        "contact" => ContactKey::parse(rest).map(|k| MtdKey::Contact(n.into(), k)),
        "sample" => SampleKey::parse(rest).map(|k| MtdKey::Sample(n.into(), k)),
        "ms_run" => MsRunKey::parse(rest).map(|k| MtdKey::MsRun(n.into(), k)),
        "assay" => AssayKey::parse(rest).map(|k| MtdKey::Assay(n.into(), k)),
        "study_variable" => {
            StudyVariableKey::parse(rest).map(|k| MtdKey::StudyVariable(n.into(), k))
        }
        "study_variable_group" => {
            StudyVariableGroupKey::parse(rest).map(|k| MtdKey::StudyVariableGroup(n.into(), k))
        }
        "protocol" => ProtocolKey::parse(rest).map(|k| MtdKey::Protocol(n.into(), k)),
        "cv" => CvKey::parse(rest).map(|k| MtdKey::Cv(n.into(), k)),
        "database" => DatabaseKey::parse(rest).map(|k| MtdKey::Database(n.into(), k)),
        _ => None,
    }
}

impl FromStr for MtdKey {
    type Err = VocabError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let err = || VocabError::new("a metadata key");
        let mut parts = s.split('-');
        let first = segment(parts.next().ok_or_else(err)?).ok_or_else(err)?;
        let second = parts.next().map(segment);
        if parts.next().is_some() {
            return Err(err());
        }
        let second = match second {
            None => None,
            Some(seg) => Some(seg.ok_or_else(err)?),
        };
        from_segments(first, second).ok_or_else(err)
    }
}

fn write_indexed<W: ?Sized, E>(
    sink: &mut W,
    prefix: &str,
    id: u32,
    write_str: fn(&mut W, &str) -> Result<(), E>,
    write_u32: fn(&mut W, u32) -> Result<(), E>,
) -> Result<(), E> {
    write_str(sink, prefix)?;
    write_str(sink, "[")?;
    write_u32(sink, id)?;
    write_str(sink, "]")
}

fn write_elem<W: ?Sized, E>(
    sink: &mut W,
    prefix: &str,
    id: u32,
    sub: impl SubKey,
    write_str: fn(&mut W, &str) -> Result<(), E>,
    write_u32: fn(&mut W, u32) -> Result<(), E>,
) -> Result<(), E> {
    write_indexed(sink, prefix, id, write_str, write_u32)?;
    let (label, index) = sub.label_and_index();
    if !label.is_empty() {
        write_str(sink, "-")?;
        write_str(sink, label)?;
        if let Some(m) = index {
            write_str(sink, "[")?;
            write_u32(sink, m)?;
            write_str(sink, "]")?;
        }
    }
    Ok(())
}

/// Emits `key` as static strings and `u32` indices without going through
/// `core::fmt::write`.
pub(super) fn write_key<W: ?Sized, E>(
    key: MtdKey,
    sink: &mut W,
    write_str: fn(&mut W, &str) -> Result<(), E>,
    write_u32: fn(&mut W, u32) -> Result<(), E>,
) -> Result<(), E> {
    match key {
        MtdKey::Version => write_str(sink, "mzTab-version"),
        MtdKey::Id => write_str(sink, "mzTab-ID"),
        MtdKey::Profile => write_str(sink, "mzTab-profile"),
        MtdKey::Title => write_str(sink, "title"),
        MtdKey::Description => write_str(sink, "description"),
        MtdKey::QuantificationMethod => write_str(sink, "quantification_method"),
        MtdKey::SmallMoleculeQuantificationUnit => {
            write_str(sink, "small_molecule-quantification_unit")
        }
        MtdKey::SmallMoleculeFeatureQuantificationUnit => {
            write_str(sink, "small_molecule_feature-quantification_unit")
        }
        MtdKey::SmallMoleculeIdentificationReliability => {
            write_str(sink, "small_molecule-identification_reliability")
        }
        MtdKey::ColunitSmallMolecule => write_str(sink, "colunit-small_molecule"),
        MtdKey::ColunitSmallMoleculeFeature => write_str(sink, "colunit-small_molecule_feature"),
        MtdKey::ColunitSmallMoleculeEvidence => write_str(sink, "colunit-small_molecule_evidence"),
        MtdKey::SampleProcessing(n) => {
            write_indexed(sink, "sample_processing", n.get(), write_str, write_u32)
        }
        MtdKey::Publication(n) => write_indexed(sink, "publication", n.get(), write_str, write_u32),
        MtdKey::Uri(n) => write_indexed(sink, "uri", n.get(), write_str, write_u32),
        MtdKey::ExternalStudyUri(n) => {
            write_indexed(sink, "external_study_uri", n.get(), write_str, write_u32)
        }
        MtdKey::Custom(n) => write_indexed(sink, "custom", n.get(), write_str, write_u32),
        MtdKey::DerivatizationAgent(n) => {
            write_indexed(sink, "derivatization_agent", n.get(), write_str, write_u32)
        }
        MtdKey::IdConfidenceMeasure(n) => {
            write_indexed(sink, "id_confidence_measure", n.get(), write_str, write_u32)
        }
        MtdKey::Instrument(n, k) => {
            write_elem(sink, "instrument", n.get(), k, write_str, write_u32)
        }
        MtdKey::Software(n, k) => write_elem(sink, "software", n.get(), k, write_str, write_u32),
        MtdKey::Contact(n, k) => write_elem(sink, "contact", n.get(), k, write_str, write_u32),
        MtdKey::Sample(n, k) => write_elem(sink, "sample", n.get(), k, write_str, write_u32),
        MtdKey::MsRun(n, k) => write_elem(sink, "ms_run", n.get(), k, write_str, write_u32),
        MtdKey::Assay(n, k) => write_elem(sink, "assay", n.get(), k, write_str, write_u32),
        MtdKey::StudyVariable(n, k) => {
            write_elem(sink, "study_variable", n.get(), k, write_str, write_u32)
        }
        MtdKey::StudyVariableGroup(n, k) => write_elem(
            sink,
            "study_variable_group",
            n.get(),
            k,
            write_str,
            write_u32,
        ),
        MtdKey::Protocol(n, k) => write_elem(sink, "protocol", n.get(), k, write_str, write_u32),
        MtdKey::Cv(n, k) => write_elem(sink, "cv", n.get(), k, write_str, write_u32),
        MtdKey::Database(n, k) => write_elem(sink, "database", n.get(), k, write_str, write_u32),
    }
}

impl fmt::Display for MtdKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_key(*self, f, fmt::Formatter::write_str, |f, n| {
            f.write_str(fmt_u32(n).as_str())
        })
    }
}

#[cfg(test)]
mod tests {
    #[cfg(target_arch = "wasm32")]
    use wasm_bindgen_test::wasm_bindgen_test as test;

    use super::MtdKey;

    #[test]
    fn from_str_round_trips() {
        assert_eq!("title".parse::<MtdKey>(), Ok(MtdKey::Title));
        assert!("bogus".parse::<MtdKey>().is_err());
    }
}
