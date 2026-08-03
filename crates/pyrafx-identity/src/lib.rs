//! OpenPyroDB identity layer — who is what, said by whom.
//!
//! Doctrine (see `docs/openpyrodb.md`): `CE ≠ GTIN ≠ SKU`, and a
//! [`CommercialProduct`] is never a direct child of a
//! [`CertifiedArticleType`]. Identity links are **explicit assertions**
//! ([`IdentityAssertion`]) with provenance and verification, because a
//! product can change certificate by market or period, and one certified
//! type can cover several references, variants or rebrandings.
//!
//! * [`PackageVariant`] carries the GTIN: a barcode belongs to a sales
//!   unit or packaging, not to an abstract product.
//! * [`BatchLot`] exists because safety actions target lots, production
//!   periods or importers — rarely "the product" as a whole.

use pyrafx_core::Id;
use pyrafx_evidence::{AssertionScope, OPENPYRODB_VERSION, VerificationStatus};
use pyrafx_model::Extensions;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Root of an OpenPyroDB identity dataset (one JSON file).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct IdentityDocument {
    /// OpenPyroDB format version, e.g. `"0.1"`.
    pub openpyrodb_version: String,
    /// Certified pyrotechnic article types.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub certified_types: Vec<CertifiedArticleType>,
    /// Certification records (CE registrations).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub certification_records: Vec<CertificationRecord>,
    /// EU notified bodies.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notified_bodies: Vec<NotifiedBody>,
    /// Commercial products.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub products: Vec<CommercialProduct>,
    /// Package variants (GTIN carriers).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub package_variants: Vec<PackageVariant>,
    /// Production batches.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub batch_lots: Vec<BatchLot>,
    /// Market placements per jurisdiction.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub market_placements: Vec<MarketPlacement>,
    /// Explicit identity links between entities.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub identity_assertions: Vec<IdentityAssertion>,
    /// Foreign fields, preserved losslessly.
    #[serde(flatten)]
    pub extensions: Extensions,
}

impl IdentityDocument {
    /// Creates an empty dataset for the current format version.
    pub fn new() -> Self {
        Self {
            openpyrodb_version: OPENPYRODB_VERSION.to_owned(),
            certified_types: Vec::new(),
            certification_records: Vec::new(),
            notified_bodies: Vec::new(),
            products: Vec::new(),
            package_variants: Vec::new(),
            batch_lots: Vec::new(),
            market_placements: Vec::new(),
            identity_assertions: Vec::new(),
            extensions: Extensions::new(),
        }
    }

    /// Every certified type a product is asserted to be covered by,
    /// through verified `CertifiedAs` identity assertions. Disputed or
    /// unreviewed links are not returned — they stay visible in
    /// [`IdentityDocument::identity_assertions`] for the audit trail.
    pub fn certified_types_of(&self, product: Id) -> Vec<&CertifiedArticleType> {
        self.identity_assertions
            .iter()
            .filter(|link| {
                link.subject == product
                    && link.relation == IdentityRelation::CertifiedAs
                    && matches!(
                        link.verification,
                        VerificationStatus::HumanVerified | VerificationStatus::Corroborated
                    )
            })
            .filter_map(|link| {
                self.certified_types
                    .iter()
                    .find(|certified| certified.id == link.target)
            })
            .collect()
    }

    /// Every package variant of a product (GTIN resolution entry point).
    pub fn package_variants_of(&self, product: Id) -> Vec<&PackageVariant> {
        self.package_variants
            .iter()
            .filter(|variant| variant.product == product)
            .collect()
    }

    /// Resolves a GTIN to its package variant, if known.
    pub fn find_by_gtin(&self, gtin: &str) -> Option<&PackageVariant> {
        self.package_variants
            .iter()
            .find(|variant| variant.gtin.as_deref() == Some(gtin))
    }
}

impl Default for IdentityDocument {
    fn default() -> Self {
        Self::new()
    }
}

/// A pyrotechnic article type covered by a certification.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CertifiedArticleType {
    /// Stable identifier.
    pub id: Id,
    /// Type designation as certified, e.g. `"Batterie 100 coups Orion"`.
    pub type_designation: String,
    /// Regulatory category code, e.g. `"F2"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    /// Foreign fields, preserved losslessly.
    #[serde(flatten)]
    pub extensions: Extensions,
}

/// A certification record attaching a registration number to a certified
/// type, delivered by a notified body, valid over a period.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CertificationRecord {
    /// Stable identifier.
    pub id: Id,
    /// The certified type.
    pub certified_type: Id,
    /// CE registration number as printed on labels.
    pub registration_number: String,
    /// Notified body that delivered the certification, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notified_body: Option<Id>,
    /// Start of validity (ISO 8601 date).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub valid_from: Option<String>,
    /// End of validity (ISO 8601 date).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub valid_until: Option<String>,
    /// Foreign fields, preserved losslessly.
    #[serde(flatten)]
    pub extensions: Extensions,
}

/// An EU notified body.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NotifiedBody {
    /// Stable identifier.
    pub id: Id,
    /// Official name.
    pub name: String,
    /// NANDO number, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nando_number: Option<String>,
    /// Country (ISO 3166-1 alpha-2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub country: Option<String>,
    /// Foreign fields, preserved losslessly.
    #[serde(flatten)]
    pub extensions: Extensions,
}

/// A commercial product as sold. Identity links to certified types are
/// NOT fields of this struct — they are [`IdentityAssertion`]s.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CommercialProduct {
    /// Stable identifier.
    pub id: Id,
    /// Product name as marketed.
    pub name: String,
    /// Manufacturer or brand name, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manufacturer: Option<String>,
    /// Foreign fields, preserved losslessly.
    #[serde(flatten)]
    pub extensions: Extensions,
}

/// One sales packaging of a product. **The GTIN lives here**: a unit, a
/// carton and a country-specific relabelling are distinct variants of the
/// same article.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PackageVariant {
    /// Stable identifier.
    pub id: Id,
    /// The commercial product packaged.
    pub product: Id,
    /// GTIN of this sales unit, when barcoded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gtin: Option<String>,
    /// Packaging description, e.g. `"carton de 6"`, `"blister FR"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Market this packaging targets (ISO 3166-1 alpha-2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub market: Option<String>,
    /// Foreign fields, preserved losslessly.
    #[serde(flatten)]
    pub extensions: Extensions,
}

/// A production batch. Safety actions (recalls, withdrawals) target lots
/// or production periods — without this level the registry would say too
/// little, or far too much.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BatchLot {
    /// Stable identifier.
    pub id: Id,
    /// The product manufactured in this batch.
    pub product: Id,
    /// Lot code as printed, e.g. `"2026-041"`.
    pub lot_code: String,
    /// Production period start (ISO 8601 date).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub produced_from: Option<String>,
    /// Production period end (ISO 8601 date).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub produced_until: Option<String>,
    /// Foreign fields, preserved losslessly.
    #[serde(flatten)]
    pub extensions: Extensions,
}

/// Role of an economic operator placing a product on a market.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PlacementRole {
    /// The manufacturer.
    Manufacturer,
    /// An importer into the jurisdiction.
    Importer,
    /// A distributor.
    Distributor,
}

/// Placement of a product on a jurisdiction's market by an operator.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MarketPlacement {
    /// Stable identifier.
    pub id: Id,
    /// The product placed on the market.
    pub product: Id,
    /// Jurisdiction (ISO 3166-1 alpha-2).
    pub jurisdiction: String,
    /// Operator name (importer, distributor…).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operator_name: Option<String>,
    /// Operator role.
    pub role: PlacementRole,
    /// Start of placement (ISO 8601 date).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub valid_from: Option<String>,
    /// End of placement (ISO 8601 date).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub valid_until: Option<String>,
    /// Foreign fields, preserved losslessly.
    #[serde(flatten)]
    pub extensions: Extensions,
}

/// Kind of identity link between two entities.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum IdentityRelation {
    /// Subject is covered by the target certified type.
    CertifiedAs,
    /// Subject is a rebranding of the target product.
    RebrandOf,
    /// Subject and target are the same article under different references.
    SameArticleAs,
    /// Subject is distributed under the target reference.
    DistributedAs,
}

/// An explicit, sourced identity link between two entities — e.g. "this
/// commercial product is covered by that certified type". Reuses the
/// evidence layer's verification and scope vocabulary: identity is a
/// claim, not a schema parent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct IdentityAssertion {
    /// Stable identifier.
    pub id: Id,
    /// Source entity of the link (e.g. a `CommercialProduct`).
    pub subject: Id,
    /// Target entity of the link (e.g. a `CertifiedArticleType`).
    pub target: Id,
    /// Kind of identity link.
    pub relation: IdentityRelation,
    /// Provenance of the claim (a `SourceDocument` in the evidence layer).
    pub source_document: Id,
    /// Verification state of the link.
    pub verification: VerificationStatus,
    /// Population the link covers (market, period, lot…).
    pub scope: AssertionScope,
    /// Creation date-time (RFC 3339).
    pub created_at: String,
    /// Foreign fields, preserved losslessly.
    #[serde(flatten)]
    pub extensions: Extensions,
}

/// JSON Schema of the identity dataset format, in canonical byte form.
/// The committed schema under `schemas/openpyrodb/` is drift-tested
/// against this function (ADR-004 doctrine).
pub fn identity_schema_string() -> Result<String, pyrafx_model::ModelError> {
    pyrafx_model::canonical::to_canonical_string(&schemars::schema_for!(IdentityDocument))
}

#[cfg(test)]
mod tests {
    use super::*;
    use pyrafx_core::Uuid;

    fn id(n: u128) -> Id {
        Id::from_uuid(Uuid::from_u128(n))
    }

    fn product(n: u128) -> CommercialProduct {
        CommercialProduct {
            id: id(n),
            name: "Pivoine rouge 75mm".to_owned(),
            manufacturer: Some("Générique".to_owned()),
            extensions: Default::default(),
        }
    }

    fn certified_link(
        subject: u128,
        target: u128,
        verification: VerificationStatus,
    ) -> IdentityAssertion {
        IdentityAssertion {
            id: id(900 + subject),
            subject: id(subject),
            target: id(target),
            relation: IdentityRelation::CertifiedAs,
            source_document: id(100),
            verification,
            scope: AssertionScope::Entity,
            created_at: "2026-08-03T10:00:00Z".to_owned(),
            extensions: Default::default(),
        }
    }

    #[test]
    fn empty_document_uses_current_version() {
        let doc = IdentityDocument::new();
        assert_eq!(doc.openpyrodb_version, OPENPYRODB_VERSION);
        assert!(doc.products.is_empty());
        assert_eq!(IdentityDocument::default(), doc);
    }

    #[test]
    fn gtin_belongs_to_package_variant_not_product() {
        let mut doc = IdentityDocument::new();
        doc.products.push(product(1));
        doc.package_variants.push(PackageVariant {
            id: id(10),
            product: id(1),
            gtin: Some("3760000000012".to_owned()),
            description: Some("unité".to_owned()),
            market: Some("FR".to_owned()),
            extensions: Default::default(),
        });
        doc.package_variants.push(PackageVariant {
            id: id(11),
            product: id(1),
            gtin: Some("3760000000029".to_owned()),
            description: Some("carton de 6".to_owned()),
            market: None,
            extensions: Default::default(),
        });
        assert_eq!(doc.package_variants_of(id(1)).len(), 2);
        assert_eq!(
            doc.find_by_gtin("3760000000029")
                .unwrap()
                .description
                .as_deref(),
            Some("carton de 6")
        );
        assert!(doc.find_by_gtin("0000000000000").is_none());
    }

    #[test]
    fn certified_types_follow_verified_assertions_only() {
        let mut doc = IdentityDocument::new();
        doc.products.push(product(1));
        for n in [20, 21, 22] {
            doc.certified_types.push(CertifiedArticleType {
                id: id(n),
                type_designation: format!("Type {n}"),
                category: Some("F3".to_owned()),
                extensions: Default::default(),
            });
        }
        doc.identity_assertions
            .push(certified_link(1, 20, VerificationStatus::Corroborated));
        doc.identity_assertions
            .push(certified_link(1, 21, VerificationStatus::Disputed));
        doc.identity_assertions
            .push(certified_link(1, 22, VerificationStatus::Unreviewed));
        let found = doc.certified_types_of(id(1));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, id(20));
        // The disputed and unreviewed links stay in the audit trail.
        assert_eq!(doc.identity_assertions.len(), 3);
    }

    #[test]
    fn one_certified_type_can_cover_rebranded_products() {
        let mut doc = IdentityDocument::new();
        doc.products.push(product(1));
        doc.products.push(product(2));
        doc.certified_types.push(CertifiedArticleType {
            id: id(20),
            type_designation: "Shared type".to_owned(),
            category: None,
            extensions: Default::default(),
        });
        doc.identity_assertions.push(IdentityAssertion {
            relation: IdentityRelation::RebrandOf,
            ..certified_link(2, 1, VerificationStatus::HumanVerified)
        });
        doc.identity_assertions
            .push(certified_link(1, 20, VerificationStatus::Corroborated));
        assert_eq!(doc.certified_types_of(id(1)).len(), 1);
        assert_eq!(
            doc.identity_assertions[0].relation,
            IdentityRelation::RebrandOf
        );
    }

    #[test]
    fn batch_lot_and_market_placement_round_trip() {
        let lot = BatchLot {
            id: id(30),
            product: id(1),
            lot_code: "2026-041".to_owned(),
            produced_from: Some("2026-01-15".to_owned()),
            produced_until: Some("2026-01-22".to_owned()),
            extensions: Default::default(),
        };
        let placement = MarketPlacement {
            id: id(40),
            product: id(1),
            jurisdiction: "FR".to_owned(),
            operator_name: Some("Pyro Distribution SAS".to_owned()),
            role: PlacementRole::Importer,
            valid_from: Some("2026-03-01".to_owned()),
            valid_until: None,
            extensions: Default::default(),
        };
        for value in [
            serde_json::to_value(&lot).unwrap(),
            serde_json::to_value(&placement).unwrap(),
        ] {
            assert!(value.is_object());
        }
        let back: BatchLot = serde_json::from_value(serde_json::to_value(&lot).unwrap()).unwrap();
        assert_eq!(back, lot);
        let back: MarketPlacement =
            serde_json::from_value(serde_json::to_value(&placement).unwrap()).unwrap();
        assert_eq!(back, placement);
        assert_eq!(
            serde_json::to_value(PlacementRole::Importer).unwrap(),
            serde_json::json!("importer")
        );
    }

    #[test]
    fn committed_identity_schema_is_in_sync() {
        // Anti-drift gate, same doctrine as schemas/v0.1 (ADR-004).
        let committed = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../schemas/openpyrodb/v0.1/identity.schema.json"
        ))
        .expect("committed identity schema exists");
        let generated = identity_schema_string().expect("generated schema");
        assert_eq!(
            committed, generated,
            "schemas/openpyrodb/v0.1/identity.schema.json is stale: regenerate it"
        );
    }
}
