//! Target-indexed CV-mapping rule checking (`X007`–`X009`).

use alloc::vec::Vec;

use super::terms::term;
use super::uses::Use;
use crate::cv::{self, Logic, Rule, RuleTerm, Target, TermLookup};
use crate::diag::code::Code;
use crate::param::Param;
use crate::validate::report::{Report, Site};

const TARGET_COUNT: usize = Target::SmeIdentificationMethod as usize + 1;

/// How one rule term judges an accession.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Match {
    Yes,
    No,
    Unknown,
}

fn matches(rule_term: &RuleTerm, accession: &str, terms: &dyn TermLookup) -> Match {
    if rule_term.use_term && accession == rule_term.accession {
        Match::Yes
    } else if !rule_term.allow_children {
        Match::No
    } else if !terms.covers(cv::prefix(accession)) {
        Match::Unknown
    } else if terms.is_descendant(accession, rule_term.accession) {
        Match::Yes
    } else {
        Match::No
    }
}

struct RuleUse<'a> {
    site: Site,
    scope: u32,
    accession: &'a str,
}

/// Evaluates all CV-mapping rules against `uses` in canonical rule order,
/// indexing `uses` by `Target` into a fixed stack array to avoid scanning
/// empty targets or allocating tree nodes.
pub(super) fn check_all(uses: &[Use<'_>], terms: &dyn TermLookup, report: &mut Report<'_, '_>) {
    let mut by_target: [Vec<RuleUse<'_>>; TARGET_COUNT] = core::array::from_fn(|_| Vec::new());
    let mut any_target = false;
    for u in uses {
        if let (Some((target, scope)), Param::Cv { accession, .. }) = (u.slot, u.param.as_param()) {
            by_target
                .get_mut(target as usize)
                .into_iter()
                .for_each(|bucket| {
                    bucket.push(RuleUse {
                        site: u.site,
                        scope,
                        accession: accession.as_str(),
                    });
                    any_target = true;
                });
        }
    }
    if !any_target {
        return;
    }
    for rule in cv::rules() {
        if let Some(target_uses) = by_target.get(rule.target as usize)
            && !target_uses.is_empty()
        {
            check_rule(rule, target_uses, terms, report);
        }
    }
}

/// `X007`-`X009` for one rule. User parameters are allowed in every field
/// (format specification, "Params"), so only CV parameters are checked;
/// a value the lookup cannot judge is skipped.
///
/// Within each `Target` bucket, `uses::collect` emits scopes in monotonically
/// non-decreasing order (ascending `IndexMap` id, `0` for document scope, or
/// ascending table row index), so per-scope XOR and repeat tracking resets in
/// place with zero tree allocations.
fn check_rule<'a>(
    rule: &Rule,
    uses: &[RuleUse<'a>],
    terms: &dyn TermLookup,
    report: &mut Report<'_, '_>,
) {
    let mut cache: Vec<(&'a str, (u64, bool, bool))> = Vec::new();
    let mut current_scope: Option<u32> = None;
    let mut active_xor = 0_u64;
    let mut first_seen: Option<&'a str> = None;
    let mut extra_seen: Vec<&'a str> = Vec::new();
    for u in uses {
        if current_scope != Some(u.scope) {
            current_scope = Some(u.scope);
            active_xor = 0;
            first_seen = None;
            extra_seen.clear();
        }
        let (mask, any_unknown, repeatable) =
            match cache.binary_search_by_key(&u.accession, |&(acc, _)| acc) {
                Ok(idx) => cache.get(idx).map_or((0, false, false), |&(_, v)| v),
                Err(at) => {
                    let entry = eval_rule_term(rule, u.accession, terms);
                    cache.insert(at, (u.accession, entry));
                    entry
                }
            };
        let detail = || term(u.accession, None, Some(rule.id));
        if mask == 0 {
            if !any_unknown {
                let severity = rule.requirement.severity();
                report.add_at(Code::CvRule, severity, u.site, detail());
            }
            continue;
        }
        if rule.logic == Logic::Xor {
            active_xor |= mask;
            if xor_non_subsumed(active_xor, rule.terms, terms) > 1 {
                report.add(Code::CvRuleXor, u.site, detail());
            }
        }
        if !repeatable {
            let duplicate = match first_seen {
                None => {
                    first_seen = Some(u.accession);
                    false
                }
                Some(first) if first == u.accession => true,
                Some(_) if extra_seen.contains(&u.accession) => true,
                Some(_) => {
                    extra_seen.push(u.accession);
                    false
                }
            };
            if duplicate {
                report.add(Code::CvRuleRepeat, u.site, detail());
            }
        }
    }
}

fn eval_rule_term(rule: &Rule, accession: &str, terms: &dyn TermLookup) -> (u64, bool, bool) {
    let mut mask = 0_u64;
    let mut any_unknown = false;
    let mut repeatable = false;
    for (idx, t) in rule.terms.iter().enumerate() {
        match matches(t, accession, terms) {
            Match::Yes => {
                mask |= u32::try_from(idx)
                    .ok()
                    .and_then(|s| 1_u64.checked_shl(s))
                    .unwrap_or(0);
                repeatable |= t.repeatable;
            }
            Match::Unknown => any_unknown = true,
            Match::No => {}
        }
    }
    (mask, any_unknown, repeatable)
}

fn xor_non_subsumed(mask: u64, rule_terms: &[RuleTerm], terms: &dyn TermLookup) -> usize {
    let mut count = 0_usize;
    for (i, ti) in rule_terms.iter().enumerate() {
        let bit_i = u32::try_from(i)
            .ok()
            .and_then(|s| 1_u64.checked_shl(s))
            .unwrap_or(0);
        if mask & bit_i == 0 {
            continue;
        }
        let subsumed = rule_terms.iter().enumerate().any(|(j, tj)| {
            let bit_j = u32::try_from(j)
                .ok()
                .and_then(|s| 1_u64.checked_shl(s))
                .unwrap_or(0);
            i != j && mask & bit_j != 0 && terms.is_descendant(ti.accession, tj.accession)
        });
        if !subsumed {
            count += 1;
        }
    }
    count
}

#[cfg(test)]
mod tests {
    #[cfg(target_arch = "wasm32")]
    use wasm_bindgen_test::wasm_bindgen_test as test;

    use super::{RuleUse, TARGET_COUNT, check_rule};
    use crate::cv::{self, Logic, Rule, RuleTerm, Target, Term, TermLookup};
    use crate::diag::code::Code;
    use crate::diag::severity::Requirement;
    use crate::model::document::MzTab;
    use crate::validate::report::{Report, Site};
    use crate::vocab::section::TableSection;

    struct TwoBranchLookup;
    impl TermLookup for TwoBranchLookup {
        fn covers(&self, prefix: &str) -> bool {
            prefix == "MS"
        }
        fn term(&self, _accession: &str) -> Option<Term<'_>> {
            None
        }
        fn is_descendant(&self, _accession: &str, _ancestor: &str) -> bool {
            false
        }
    }

    #[test]
    fn xor_rule_across_multiple_uses_in_same_scope() {
        static RULE: Rule = Rule {
            id: "test_xor",
            target: Target::InstrumentAnalyzer,
            requirement: Requirement::Must,
            logic: Logic::Xor,
            terms: &[
                RuleTerm {
                    accession: "MS:100",
                    name: "branch a",
                    use_term: true,
                    allow_children: true,
                    repeatable: false,
                },
                RuleTerm {
                    accession: "MS:200",
                    name: "branch b",
                    use_term: true,
                    allow_children: true,
                    repeatable: false,
                },
            ],
        };
        assert_eq!(TARGET_COUNT, 31);
        assert!(
            cv::rules()
                .iter()
                .all(|r| (r.target as usize) < TARGET_COUNT)
        );
        assert!(TwoBranchLookup.term("MS:1").is_none());
        let mztab = MzTab::default();
        let mut report = Report::new(&mztab);
        let uses = [
            RuleUse {
                site: Site::Column(TableSection::Sme, 0),
                scope: 1,
                accession: "MS:100",
            },
            RuleUse {
                site: Site::Column(TableSection::Sme, 0),
                scope: 1,
                accession: "MS:100",
            },
            RuleUse {
                site: Site::Column(TableSection::Sme, 1),
                scope: 1,
                accession: "MS:200",
            },
            RuleUse {
                site: Site::Column(TableSection::Sme, 1),
                scope: 1,
                accession: "MS:200",
            },
            RuleUse {
                site: Site::Column(TableSection::Sme, 0),
                scope: 2,
                accession: "MS:100",
            },
        ];
        check_rule(&RULE, &uses, &TwoBranchLookup, &mut report);
        let findings = report.into_findings();
        assert_eq!(
            findings
                .iter()
                .filter(|f| f.code == Code::CvRuleXor)
                .count(),
            2
        );
        assert_eq!(
            findings
                .iter()
                .filter(|f| f.code == Code::CvRuleRepeat)
                .count(),
            2
        );
    }
}
