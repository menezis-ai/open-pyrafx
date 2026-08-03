//! Evidence data model — the heart of OpenPyroDB.
//!
//! Doctrine (see `docs/openpyrodb.md`):
//!
//! * **Every fact is a sourced assertion.** A product sheet is only a
//!   materialized view over [`Assertion`]s; it never holds truth directly.
//! * **Provenance carries its license.** Imported data keeps the license of
//!   its source (RappelConso stays Etalab 2.0, registry imports keep
//!   theirs). Only community-created data is CC0.
//! * **Unknown is not false.** The evidence layer records what is known,
//!   by whom, with which method and which verification — never a
//!   pessimistic guess disguised as a measurement.
//! * **Dates are ISO 8601 strings** (`YYYY-MM-DD` or RFC 3339 date-time),
//!   so the model stays integer/string-only and dependency-free.

use pyrafx_core::Id;
use pyrafx_model::Extensions;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Current OpenPyroDB data format version.
pub const OPENPYRODB_VERSION: &str = "0.1";

/// Root of an OpenPyroDB evidence dataset (one JSON file).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EvidenceDocument {
    /// OpenPyroDB format version, e.g. `"0.1"`.
    pub openpyrodb_version: String,
    /// Provenance descriptors referenced by assertions and reviews.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub source_documents: Vec<SourceDocument>,
    /// Sourced facts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assertions: Vec<Assertion>,
    /// Human reviews of assertions (double-validation workflow).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reviews: Vec<Review>,
    /// Foreign fields, preserved losslessly.
    #[serde(flatten)]
    pub extensions: Extensions,
}

impl EvidenceDocument {
    /// Creates an empty dataset for the current format version.
    pub fn new() -> Self {
        Self {
            openpyrodb_version: OPENPYRODB_VERSION.to_owned(),
            source_documents: Vec::new(),
            assertions: Vec::new(),
            reviews: Vec::new(),
            extensions: Extensions::new(),
        }
    }
}

impl Default for EvidenceDocument {
    fn default() -> Self {
        Self::new()
    }
}

/// Provenance and licensing of an imported or community-produced source.
///
/// The license fields are normative: a dataset built from RappelConso is
/// redistributed under Licence Ouverte 2.0 with attribution, never
/// silently relicensed to CC0.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SourceDocument {
    /// Stable source identifier.
    pub id: Id,
    /// Publishing organization, e.g. `"DGCCRF"`.
    pub publisher: String,
    /// Dataset or document name, e.g. `"RappelConso V2"`.
    pub dataset_name: String,
    /// SPDX-style license expression, e.g. `"CC0-1.0"`, `"etalab-2.0"`,
    /// `"proprietary"`.
    pub source_license: String,
    /// Attribution text required by the license, when any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attribution_text: Option<String>,
    /// Canonical URI of the source.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_uri: Option<String>,
    /// Last update date published by the source (ISO 8601).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_updated_at: Option<String>,
    /// Retrieval date-time (RFC 3339).
    pub retrieved_at: String,
    /// Lowercase hex SHA-256 of the immutable raw snapshot, when archived.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    /// Foreign fields, preserved losslessly.
    #[serde(flatten)]
    pub extensions: Extensions,
}

/// What an assertion is about, expressed as a predicate over an entity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Predicate {
    /// Net explosive content (mass).
    NetExplosiveContent,
    /// Minimum safety distance.
    SafetyDistance,
    /// Regulatory article category (F1–F4, P1, P2, T1, T2…).
    ArticleCategory,
    /// Peak acoustic level.
    NoisePeakLevel,
    /// Presence and mass of a chemical substance.
    ContainsSubstance,
    /// CE registration number.
    CeRegistrationNumber,
    /// Global Trade Item Number.
    Gtin,
    /// Stock-keeping unit.
    Sku,
    /// Predicate outside the controlled vocabulary.
    Custom(String),
}

/// Typed value carried by an assertion. Integer units only — the same
/// zero-float doctrine as the `.pyra` format. Serialized adjacently:
/// `{"type": "mass_mg", "value": 120500}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum TypedValue {
    /// Free or coded text (category, registration number, GTIN…).
    Text(String),
    /// Mass in milligrams.
    MassMg(u64),
    /// Distance in millimeters.
    DistanceMm(i64),
    /// Acoustic level in milli-dB at the documented reference distance.
    NoiseMdb(u32),
    /// Boolean fact.
    Bool(bool),
    /// Mass of one chemical substance.
    SubstanceMass {
        /// Substance identifier in the registry vocabulary.
        substance_id: String,
        /// Mass in milligrams.
        mass_mg: u64,
    },
}

/// Who stands behind an assertion.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceAuthority {
    /// Market-surveillance or regulatory authority.
    PublicAuthority,
    /// EU notified body.
    NotifiedBody,
    /// Manufacturer, importer or distributor.
    EconomicOperator,
    /// Independent test laboratory.
    IndependentLaboratory,
    /// Community contributor.
    CommunityContributor,
    /// Automated inference (weakest authority).
    InferenceEngine,
}

/// How the assertion was produced.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceMethod {
    /// Bulk import from a public registry.
    RegistryImport,
    /// Signed document (declaration of conformity, certificate).
    SignedDocument,
    /// Photograph of the physical label.
    LabelPhotograph,
    /// Barcode/GTIN scan.
    BarcodeScan,
    /// Laboratory chemical analysis.
    LaboratoryAnalysis,
    /// Calibrated acoustic measurement.
    AcousticMeasurement,
    /// Manual bibliographic research.
    ManualResearch,
    /// Statistical inference (weakest method).
    StatisticalInference,
}

/// Verification state of an assertion. `Disputed` blocks publication of a
/// resolved projection; `Superseded`/`Rejected` retire the assertion.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum VerificationStatus {
    /// Not yet looked at by anyone.
    Unreviewed,
    /// Extracted by a machine (OCR, parser), awaiting human review.
    MachineExtracted,
    /// Confirmed by one human reviewer.
    HumanVerified,
    /// Confirmed by two concordant human reviews (publication grade).
    Corroborated,
    /// Contradicted by a reviewer; resolution is blocked.
    Disputed,
    /// Replaced by a newer assertion.
    Superseded,
    /// Withdrawn as invalid.
    Rejected,
}

/// Population an assertion applies to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AssertionScope {
    /// Exactly the subject entity.
    Entity,
    /// Any item sold under this GTIN.
    Gtin {
        /// The GTIN code.
        gtin: String,
    },
    /// A specific batch/lot code.
    Lot {
        /// The lot code as printed.
        lot: String,
    },
    /// A production period (ISO dates, inclusive).
    Period {
        /// Start date (ISO 8601).
        from: String,
        /// End date (ISO 8601).
        to: String,
    },
    /// A jurisdiction (ISO 3166-1 alpha-2).
    Jurisdiction {
        /// Country code (ISO 3166-1 alpha-2).
        code: String,
    },
    /// Scope not established.
    Unknown,
}

/// One sourced fact about an entity.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Assertion {
    /// Stable assertion identifier.
    pub id: Id,
    /// Entity the fact is about (a `CommercialProduct`, `PackageVariant`…
    /// from `pyrafx-identity`, or any external entity).
    pub subject: Id,
    /// What kind of fact this is.
    pub predicate: Predicate,
    /// The asserted value.
    pub value: TypedValue,
    /// Provenance of the fact.
    pub source_document: Id,
    /// Authority behind the source.
    pub authority: EvidenceAuthority,
    /// Production method.
    pub method: EvidenceMethod,
    /// Population the assertion covers.
    pub scope: AssertionScope,
    /// Verification state.
    pub verification: VerificationStatus,
    /// Milli-confidence of the source chain, 0–1000 (informational;
    /// resolution policy ranks verification status first).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence: Option<u16>,
    /// Start of validity (ISO 8601 date).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub valid_from: Option<String>,
    /// End of validity (ISO 8601 date).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub valid_until: Option<String>,
    /// Creation date-time (RFC 3339).
    pub created_at: String,
    /// Foreign fields, preserved losslessly.
    #[serde(flatten)]
    pub extensions: Extensions,
}

/// Outcome of a human review of an assertion.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum ReviewOutcome {
    /// The reviewer confirms the asserted value.
    Confirm,
    /// The reviewer asserts a different value.
    Correct {
        /// The corrected value.
        value: TypedValue,
    },
    /// The reviewer disputes the assertion (blocks publication).
    Dispute {
        /// Why the assertion is disputed.
        reason: String,
    },
}

/// A human review, part of the double-validation workflow for critical
/// fields (CE number, category, NEC): one machine extraction plus two
/// concordant human reviews make a [`VerificationStatus::Corroborated`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Review {
    /// Stable review identifier.
    pub id: Id,
    /// Reviewed assertion.
    pub assertion: Id,
    /// Reviewer identifier (contributor pseudonym).
    pub reviewer: String,
    /// Review outcome.
    pub outcome: ReviewOutcome,
    /// Review date-time (RFC 3339).
    pub created_at: String,
    /// Foreign fields, preserved losslessly.
    #[serde(flatten)]
    pub extensions: Extensions,
}
