//! Deterministic conflict resolution over assertions.
//!
//! OpenPyroDB never silently replaces a value with another: it keeps the
//! conflict, surfaces it, and only then produces a resolved projection.
//! [`resolve`] implements the projection policy — pure function, no clock,
//! no randomness: the same assertion set always resolves the same way.
//!
//! Callers pre-filter assertions by `(subject, predicate)` and by temporal
//! validity (`valid_from`/`valid_until` are compared against a date the
//! *caller* chooses — this crate never reads a wall clock).

use crate::model::{Assertion, EvidenceAuthority, VerificationStatus};

/// Outcome of resolving a set of competing assertions.
#[derive(Debug, Clone, PartialEq)]
pub enum Resolution<'a> {
    /// No usable assertion (all superseded/rejected, or none given).
    Empty,
    /// One assertion wins the projection.
    Resolved(&'a Assertion),
    /// The evidence is contradictory; publication must stay blocked.
    Conflict(Vec<&'a Assertion>),
}

/// Rank of a verification status in the resolution order.
const fn verification_rank(status: VerificationStatus) -> u8 {
    match status {
        VerificationStatus::Corroborated => 4,
        VerificationStatus::HumanVerified => 3,
        VerificationStatus::MachineExtracted => 2,
        VerificationStatus::Unreviewed => 1,
        // Disputed assertions force a conflict before ranking happens;
        // Superseded/Rejected are filtered out.
        VerificationStatus::Disputed
        | VerificationStatus::Superseded
        | VerificationStatus::Rejected => 0,
    }
}

/// Rank of an authority in the resolution order.
const fn authority_rank(authority: EvidenceAuthority) -> u8 {
    match authority {
        EvidenceAuthority::PublicAuthority => 6,
        EvidenceAuthority::NotifiedBody => 5,
        EvidenceAuthority::IndependentLaboratory => 4,
        EvidenceAuthority::EconomicOperator => 3,
        EvidenceAuthority::CommunityContributor => 2,
        EvidenceAuthority::InferenceEngine => 1,
    }
}

/// Resolves competing assertions about the same fact.
///
/// Policy, in order:
///
/// 1. `Superseded` and `Rejected` assertions are retired.
/// 2. Any remaining `Disputed` assertion blocks resolution → `Conflict`.
/// 3. Otherwise assertions are ranked by verification status, then
///    authority, then oldest `created_at`, then id (total deterministic
///    order).
/// 4. A single top assertion wins. Several assertions tied at the top
///    with *different* values → `Conflict`; with the same value, the
///    first of the order wins.
pub fn resolve<'a, I>(assertions: I) -> Resolution<'a>
where
    I: IntoIterator<Item = &'a Assertion>,
{
    let mut candidates: Vec<&Assertion> = assertions
        .into_iter()
        .filter(|a| {
            !matches!(
                a.verification,
                VerificationStatus::Superseded | VerificationStatus::Rejected
            )
        })
        .collect();

    if candidates.is_empty() {
        return Resolution::Empty;
    }

    if candidates
        .iter()
        .any(|a| a.verification == VerificationStatus::Disputed)
    {
        return Resolution::Conflict(candidates);
    }

    candidates.sort_by(|a, b| {
        verification_rank(b.verification)
            .cmp(&verification_rank(a.verification))
            .then_with(|| authority_rank(b.authority).cmp(&authority_rank(a.authority)))
            .then_with(|| a.created_at.cmp(&b.created_at))
            .then_with(|| a.id.to_string().cmp(&b.id.to_string()))
    });

    let top = candidates[0];
    let tied: Vec<&Assertion> = candidates
        .iter()
        .take_while(|a| {
            verification_rank(a.verification) == verification_rank(top.verification)
                && authority_rank(a.authority) == authority_rank(top.authority)
        })
        .copied()
        .collect();

    if tied.len() > 1 && tied.iter().any(|a| a.value != top.value) {
        return Resolution::Conflict(tied);
    }
    Resolution::Resolved(top)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AssertionScope, EvidenceMethod, Predicate, TypedValue};
    use pyrafx_core::Uuid;

    fn assertion(
        n: u128,
        verification: VerificationStatus,
        authority: EvidenceAuthority,
        value: TypedValue,
    ) -> Assertion {
        Assertion {
            id: pyrafx_core::Id::from_uuid(Uuid::from_u128(n)),
            subject: pyrafx_core::Id::from_uuid(Uuid::from_u128(1000)),
            predicate: Predicate::NetExplosiveContent,
            value,
            source_document: pyrafx_core::Id::from_uuid(Uuid::from_u128(2000)),
            authority,
            method: EvidenceMethod::RegistryImport,
            scope: AssertionScope::Entity,
            verification,
            confidence: None,
            valid_from: None,
            valid_until: None,
            created_at: "2026-08-01T00:00:00Z".to_owned(),
            extensions: Default::default(),
        }
    }

    #[test]
    fn empty_input_resolves_to_empty() {
        let assertions: Vec<Assertion> = Vec::new();
        assert_eq!(resolve(assertions.iter()), Resolution::Empty);
    }

    #[test]
    fn superseded_and_rejected_are_retired() {
        let retired = assertion(
            1,
            VerificationStatus::Superseded,
            EvidenceAuthority::PublicAuthority,
            TypedValue::MassMg(100),
        );
        let active = assertion(
            2,
            VerificationStatus::Unreviewed,
            EvidenceAuthority::CommunityContributor,
            TypedValue::MassMg(120),
        );
        let assertions = Vec::from([retired, active]);
        match resolve(assertions.iter()) {
            Resolution::Resolved(winner) => {
                assert_eq!(winner.value, TypedValue::MassMg(120));
            }
            other => panic!("expected resolution, got {other:?}"),
        }
    }

    #[test]
    fn disputed_blocks_resolution() {
        let good = assertion(
            1,
            VerificationStatus::Corroborated,
            EvidenceAuthority::NotifiedBody,
            TypedValue::MassMg(100),
        );
        let disputed = assertion(
            2,
            VerificationStatus::Disputed,
            EvidenceAuthority::CommunityContributor,
            TypedValue::MassMg(999),
        );
        let assertions = Vec::from([good, disputed]);
        match resolve(assertions.iter()) {
            Resolution::Conflict(stuck) => assert_eq!(stuck.len(), 2),
            other => panic!("expected conflict, got {other:?}"),
        }
    }

    #[test]
    fn corroborated_beats_unreviewed() {
        let weak = assertion(
            1,
            VerificationStatus::Unreviewed,
            EvidenceAuthority::PublicAuthority,
            TypedValue::MassMg(100),
        );
        let strong = assertion(
            2,
            VerificationStatus::Corroborated,
            EvidenceAuthority::CommunityContributor,
            TypedValue::MassMg(120),
        );
        let assertions = Vec::from([weak, strong]);
        match resolve(assertions.iter()) {
            Resolution::Resolved(winner) => {
                assert_eq!(winner.value, TypedValue::MassMg(120));
            }
            other => panic!("expected resolution, got {other:?}"),
        }
    }

    #[test]
    fn tied_rank_with_different_values_conflicts() {
        let a = assertion(
            1,
            VerificationStatus::HumanVerified,
            EvidenceAuthority::IndependentLaboratory,
            TypedValue::MassMg(100),
        );
        let b = assertion(
            2,
            VerificationStatus::HumanVerified,
            EvidenceAuthority::IndependentLaboratory,
            TypedValue::MassMg(125),
        );
        let assertions = Vec::from([a, b]);
        match resolve(assertions.iter()) {
            Resolution::Conflict(tied) => assert_eq!(tied.len(), 2),
            other => panic!("expected conflict, got {other:?}"),
        }
    }

    #[test]
    fn tied_rank_with_same_value_resolves_deterministically() {
        let a = assertion(
            2,
            VerificationStatus::HumanVerified,
            EvidenceAuthority::IndependentLaboratory,
            TypedValue::MassMg(100),
        );
        let b = assertion(
            1,
            VerificationStatus::HumanVerified,
            EvidenceAuthority::IndependentLaboratory,
            TypedValue::MassMg(100),
        );
        let assertions = Vec::from([a, b]);
        let first = resolve(assertions.iter());
        let second = resolve(assertions.iter());
        assert_eq!(first, second);
        assert!(matches!(first, Resolution::Resolved(_)));
    }
}
