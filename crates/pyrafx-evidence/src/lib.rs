//! OpenPyroDB evidence layer — sourced assertions and their resolution.
//!
//! This crate is the heart of OpenPyroDB: a register of **assertions with
//! provenance**, not a product catalog. A product sheet is a materialized
//! view over assertions; the score engine (`pyrafx-scoring`, later) reads
//! projections built from them. See `docs/openpyrodb.md`.

pub mod model;
pub mod resolve;

pub use model::{
    Assertion, AssertionScope, EvidenceAuthority, EvidenceDocument, EvidenceMethod,
    OPENPYRODB_VERSION, Predicate, Review, ReviewOutcome, SourceDocument, TypedValue,
    VerificationStatus,
};
pub use resolve::{Resolution, resolve};

/// JSON Schema of the evidence dataset format, in canonical byte form.
/// The committed schema under `schemas/openpyrodb/` is drift-tested
/// against this function (ADR-004 doctrine).
pub fn evidence_schema_string() -> Result<String, pyrafx_model::ModelError> {
    pyrafx_model::canonical::to_canonical_string(&schemars::schema_for!(EvidenceDocument))
}

#[cfg(test)]
mod tests {
    use super::*;
    use pyrafx_core::Uuid;

    fn id(n: u128) -> pyrafx_core::Id {
        pyrafx_core::Id::from_uuid(Uuid::from_u128(n))
    }

    fn sample_source() -> SourceDocument {
        SourceDocument {
            id: id(100),
            publisher: "DGCCRF".to_owned(),
            dataset_name: "RappelConso V2".to_owned(),
            source_license: "etalab-2.0".to_owned(),
            attribution_text: Some("DGCCRF — RappelConso V2".to_owned()),
            source_uri: Some("https://rappel.conso.gouv.fr/".to_owned()),
            source_updated_at: Some("2026-08-01".to_owned()),
            retrieved_at: "2026-08-03T10:00:00Z".to_owned(),
            sha256: None,
            extensions: Default::default(),
        }
    }

    #[test]
    fn empty_document_uses_current_version() {
        let doc = EvidenceDocument::new();
        assert_eq!(doc.openpyrodb_version, OPENPYRODB_VERSION);
        assert!(doc.assertions.is_empty());
        assert_eq!(EvidenceDocument::default(), doc);
    }

    #[test]
    fn source_document_keeps_its_license_and_attribution() {
        let source = sample_source();
        let json = serde_json::to_value(&source).expect("serializes");
        assert_eq!(json["source_license"], "etalab-2.0");
        assert_eq!(json["publisher"], "DGCCRF");
        let back: SourceDocument = serde_json::from_value(json).expect("round-trips");
        assert_eq!(back, source);
    }

    #[test]
    fn assertion_round_trips_with_custom_predicate() {
        let assertion = Assertion {
            id: id(1),
            subject: id(2),
            predicate: Predicate::Custom("flash_point".to_owned()),
            value: TypedValue::SubstanceMass {
                substance_id: "kclo4".to_owned(),
                mass_mg: 120_000,
            },
            source_document: id(100),
            authority: EvidenceAuthority::IndependentLaboratory,
            method: EvidenceMethod::LaboratoryAnalysis,
            scope: AssertionScope::Lot {
                lot: "2026-041".to_owned(),
            },
            verification: VerificationStatus::Corroborated,
            confidence: Some(900),
            valid_from: Some("2026-01-01".to_owned()),
            valid_until: None,
            created_at: "2026-08-03T10:00:00Z".to_owned(),
            extensions: Default::default(),
        };
        let json = serde_json::to_value(&assertion).expect("serializes");
        assert_eq!(json["predicate"]["custom"], "flash_point");
        assert_eq!(json["value"]["type"], "substance_mass");
        assert_eq!(json["value"]["value"]["mass_mg"], 120_000);
        assert_eq!(json["scope"]["kind"], "lot");
        let back: Assertion = serde_json::from_value(json).expect("round-trips");
        assert_eq!(back, assertion);
    }

    #[test]
    fn enums_serialize_snake_case() {
        assert_eq!(
            serde_json::to_value(EvidenceAuthority::NotifiedBody).unwrap(),
            serde_json::json!("notified_body")
        );
        assert_eq!(
            serde_json::to_value(VerificationStatus::MachineExtracted).unwrap(),
            serde_json::json!("machine_extracted")
        );
        assert_eq!(
            serde_json::to_value(EvidenceMethod::LabelPhotograph).unwrap(),
            serde_json::json!("label_photograph")
        );
    }

    #[test]
    fn review_outcome_variants_round_trip() {
        for outcome in [
            ReviewOutcome::Confirm,
            ReviewOutcome::Correct {
                value: TypedValue::MassMg(42),
            },
            ReviewOutcome::Dispute {
                reason: "OCR misread".to_owned(),
            },
        ] {
            let review = Review {
                id: id(10),
                assertion: id(1),
                reviewer: "julien".to_owned(),
                outcome,
                created_at: "2026-08-03T11:00:00Z".to_owned(),
                extensions: Default::default(),
            };
            let json = serde_json::to_value(&review).expect("serializes");
            let back: Review = serde_json::from_value(json).expect("round-trips");
            assert_eq!(back, review);
        }
    }

    #[test]
    fn committed_evidence_schema_is_in_sync() {
        // Anti-drift gate, same doctrine as schemas/v0.1 (ADR-004).
        let committed = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../schemas/openpyrodb/v0.1/evidence.schema.json"
        ))
        .expect("committed evidence schema exists");
        let generated = evidence_schema_string().expect("generated schema");
        assert_eq!(
            committed, generated,
            "schemas/openpyrodb/v0.1/evidence.schema.json is stale: regenerate it"
        );
    }

    #[test]
    fn example_dataset_parses_and_conflicts_as_documented() {
        // The committed example carries an OCR-extracted NEC disputed by a
        // moderator against a corroborated lab measurement: resolution must
        // block, not pick a winner.
        let content = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../data/openpyrodb/v0.1/example-assertions.json"
        ))
        .expect("example dataset exists");
        let doc: EvidenceDocument = serde_json::from_str(&content).expect("example parses");
        assert_eq!(doc.openpyrodb_version, OPENPYRODB_VERSION);
        assert_eq!(doc.assertions.len(), 3);
        assert_eq!(doc.reviews.len(), 1);

        let nec = doc
            .assertions
            .iter()
            .filter(|a| a.predicate == Predicate::NetExplosiveContent);
        assert!(
            matches!(resolve(nec), Resolution::Conflict(_)),
            "disputed OCR vs corroborated lab must stay a conflict"
        );

        let noise = doc
            .assertions
            .iter()
            .filter(|a| a.predicate == Predicate::NoisePeakLevel);
        match resolve(noise) {
            Resolution::Resolved(winner) => {
                assert_eq!(winner.value, TypedValue::NoiseMdb(115_000));
            }
            other => panic!("expected resolution, got {other:?}"),
        }

        // Every assertion's source resolves to a declared source document.
        for assertion in &doc.assertions {
            assert!(
                doc.source_documents
                    .iter()
                    .any(|s| s.id == assertion.source_document),
                "assertion {} has dangling source",
                assertion.id
            );
        }
    }
}
