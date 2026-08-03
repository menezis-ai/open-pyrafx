# OpenPyroDB — a register of assertions, not a product catalog

**License of this document and the `schemas/openpyrodb/` schemas: CC0 1.0
Universal**

OpenPyroDB is the public knowledge layer of the PyraFX ecosystem: what is
sold, under which certification, with which documented properties, and
which safety actions apply. It is deliberately built **evidence first**:

1. **Every fact is a sourced assertion.** A product sheet is only a
   materialized *view* over assertions. Nothing enters a projection
   without a source, an authority, a method and a verification status.
2. **Unknown is not false.** Missing data is recorded as missing. The
   evidence layer never invents a pessimistic value and passes it off as
   a measurement; conservative *decisions* belong to policy engines
   (`DecisionPolicy`, later in `pyrafx-scoring`), not to the data.
3. **Conflicts are kept, not erased.** Two contradictory assertions
   coexist; resolution is explicit and deterministic (see
   *Resolution policy* below), and a `disputed` assertion blocks
   publication of the projected value.
4. **Provenance carries its license.** Only community-created data is
   CC0. Imported datasets keep their own license and attribution
   (RappelConso: Licence Ouverte 2.0; national registries: their own
   terms). Public availability of a register does not make it free to
   relicense.

## Layers

| Crate              | Role |
| ------------------ | ---- |
| `pyrafx-evidence`  | `Assertion`, `SourceDocument`, `Review`, scopes, verification, deterministic `resolve()` |
| `pyrafx-identity`  | `CertifiedArticleType`, `CertificationRecord`, `NotifiedBody`, `CommercialProduct`, `PackageVariant`, `BatchLot`, `MarketPlacement`, `IdentityAssertion` |

Later milestones (in this order, per the project doctrine): one
regulatory connector → RappelConso ingestion → CE/SKU/GTIN resolution →
safety actions (`MarketSafetyAction`, `pyrafx-safety-intel`) → scoring
(`pyrafx-scoring`, with uncertainty intervals, completeness and decision
policies). The score comes **after** the registry understands its data.

## Identity doctrine

* **CE ≠ GTIN ≠ SKU.** A CE registration number identifies a certified
  *type*; a GTIN identifies a *sales unit* (package variant); a SKU is a
  merchant's stock code. Conflating them corrupts recalls.
* **No forced hierarchy.** A `CommercialProduct` is never a schema child
  of a `CertifiedArticleType`. Coverage is an `IdentityAssertion` —
  explicit, sourced, verifiable, scoped (a product can change certificate
  by market or period; one certified type can cover rebrandings).
* **The GTIN lives on `PackageVariant`.** Unit, carton and
  country-specific relabelling are distinct variants of the same article.
* **`BatchLot` exists.** Safety actions target lots, production periods
  or importers — almost never "the product" as a whole.

## Evidence doctrine

* The **level of proof belongs to each assertion**, not to the product.
  One product can hold a level-A CE number, a level-B NEC, a level-C
  acoustic measurement and a contested rebranding simultaneously.
* Three axes describe every assertion (the UI may fold them into a
  synthetic A–D letter for humans):
  `EvidenceAuthority` (who), `EvidenceMethod` (how),
  `VerificationStatus` (how checked).
* **Critical-field double validation.** CE number, category and NEC reach
  `corroborated` only after one machine extraction **plus two concordant
  human reviews**. A disagreement sets `disputed` and blocks publication.
* OCR and other extractors never write product sheets: they emit
  `machine_extracted` assertions (ideally with the image region) that
  humans then confirm.

## Resolution policy (`pyrafx_evidence::resolve`)

Deterministic — no clock, no randomness; callers pre-filter by
`(subject, predicate)` and by the date *they* choose:

1. `superseded` and `rejected` assertions are retired.
2. Any remaining `disputed` assertion → **Conflict** (publication stays
   blocked).
3. Rank by verification status (`corroborated` > `human_verified` >
   `machine_extracted` > `unreviewed`), then authority (public authority
   > notified body > independent laboratory > economic operator >
   community > inference), then oldest `created_at`, then id.
4. One top assertion wins → **Resolved**. Several top assertions with
   different values → **Conflict**.

## Data layout

```
data/openpyrodb/v0.1/        # datasets (JSON, CC0 when community-created)
schemas/openpyrodb/v0.1/     # generated JSON Schemas (CC0), drift-tested
```

Datasets are plain JSON documents (`EvidenceDocument`,
`IdentityDocument`), canonically serializable, hashable and diffable with
standard tools — same discipline as `.pyra` files.
