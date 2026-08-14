# Architecture — PyraFX

## Repository layout

```
open-pyrafx/
├── crates/
│   ├── pyrafx-core/        # SI primitives, zero floats: Micros(u64), Millimeters(i64), …
│   ├── pyrafx-model/       # v0.1 entities, canonical serde, migrations, JSON Schema
│   ├── pyrafx-validation/  # semantic rules E001–E007 / W001–W007 (channel collision matrix)
│   ├── pyrafx-diff/        # identity-based, field-level show diff (M2)
│   ├── pyrafx-export/      # vendor-neutral exporters behind a trait; generic-csv dialect (M2)
│   ├── pyrafx-evidence/    # OpenPyroDB: sourced assertions, reviews, deterministic resolve (M2)
│   ├── pyrafx-identity/    # OpenPyroDB: certified types, products, GTIN variants, lots (M2)
│   ├── pyrafx-physics/     # deterministic ballistics + wind/drag fallout envelopes (M3-A/B)
│   ├── pyrafx-safety/      # show-wide zone checks and safety-plan reports (M3-C)
│   └── pyrafx-cli/         # `pyrafx`: validate / inspect / canonicalize / schema / diff / export / safety-plan
├── schemas/v0.1/           # generated JSON Schema (CC0), drift-tested in CI
├── schemas/openpyrodb/v0.1/# generated OpenPyroDB schemas — evidence + identity (CC0)
├── data/openpyrodb/v0.1/   # OpenPyroDB datasets (CC0 when community-created)
├── docs/                   # spec (CC0), safety contract, this file
├── examples/demo.pyra      # golden example (canonical bytes, tested)
└── fixtures/               # valid & invalid documents, canonicalization conformance vectors (CC0)
```

Licensing is layered on purpose: **CC0** for the format artifacts (spec,
schemas, fixtures), **MPL-2.0** for the engine code. The commercial product
(MenezisFX Studio) lives in a *separate, proprietary* repository — nothing
proprietary ever lands here.

## ADR-001 — Naming and licensing split

* **PyraFX** names the open standard and its engine. The standard must be
  adoptable by competitors (that is what kills proprietary lock-in), so the
  spec is CC0 and the engine is MPL-2.0 (file-level copyleft: improvements
  to covered files flow back, commercial reuse stays possible).
* **MenezisFX** names the business (Menezis SL, https://menezis.ai) and the
  future commercial Studio.

## ADR-002 — Zero floats, integer SI units

Time is `Micros(u64)`; distances `Millimeters(i64)`; angles
`MilliDegrees(i32)`; masses `Milligrams(u64)`; velocities `MmPerSec(i64)`.
Rationale: document equality, hashing and simulation must be bit-exact
across machines and across time. Floats make that unprovable. The cost
(authors think in SI anyway) is negligible.

## ADR-003 — Single-file container for v0.1

A `.pyra` is one canonical JSON text file. The alternative considered was a
directory/ZIP bundle (`show/ + assets/…`). Rejected for v0.1 because a
single file makes hashing, signing, diffing and `git` storage trivial, and
validation needs no archive layer. Assets are referenced by URI + optional
SHA-256. A bundle profile (directory or ZIP with a `manifest.json`) is the
planned v0.2 evolution — it will be an *additional* container, not a format
break.

## ADR-004 — The schema is generated, never handwritten

`schemas/v0.1/pyrafx.schema.json` is produced by `schemars` from the Rust
types in `pyrafx-model`. A unit test compares the committed schema to a
freshly generated one and fails on any byte difference. The Rust types are
the single source of truth; documentation and schema can lag, CI will say
so.

## ADR-005 — Lossless foreign extensions

Every entity captures unknown fields (`#[serde(flatten)]` into a sorted map)
and re-emits them. Rationale: a standard that silently amputates what it
doesn't understand teaches the industry not to trust it. Round-trip
fidelity is tested, including with vendor-flavoured fixture data.

## ADR-006 — Strict member-name uniqueness at parse time

`serde_json`'s `BTreeMap`-backed `Value` silently keeps the *last*
occurrence of a duplicated object member, so `{"name":"A","name":"B"}`
would parse as show "B" while a first-wins parser reads show "A" — two
different shows from the same bytes, fatal for a format whose identity is
a canonical hash. The reference parser therefore rejects any duplicate
member name at any depth, where equality is judged after JSON escape
decoding and Unicode NFC normalization (the same normalization the
canonical form applies). Enforced by `crates/pyrafx-model/src/strict.rs`, pinned
by the conformance vectors (`fixtures/canonicalization/`), and classified
as a safety issue per `docs/safety-contract.md` §5.

## Determinism decisions

* `serde_json` is built **without** `preserve_order` → `Value` maps are
  `BTreeMap` → canonical key order for free.
* Canonical strings are NFC-normalized (`unicode-normalization`), keys
  included.
* `EffectDef.seed: u64` is part of the format since v0.1, so the physics
  engine has its reproducibility anchor without a format break. M3-A uses
  ChaCha8 (`rand_chacha`) and versioned renderer-neutral events; see
  `docs/physics.md`.

## ADR-007 — Physics outputs are integer, renderer-neutral and versioned

**Decision.** `pyrafx-physics` emits initial ballistic states and component
events, not frames or meshes. Observable calculations use checked integer or
Q30 fixed-point arithmetic. Every result names its model version, and golden
ChaCha8 vectors lock random-draw ordering.

**Why.** Rendering frame rate, GPU APIs and floating-point behavior vary by
consumer and platform. Keeping those concerns downstream preserves exact
simulation inputs for previews, diffs and later audited safety calculations.
Changing any event-producing equation or random-draw order requires a new
model identifier.

## ADR-008 — Fallout assumptions are explicit report inputs

**Decision.** M3-B accepts wind layers, a drag model, terminal velocity,
ground plane, integration limits and horizontal margin as runtime inputs. It
does not add policy fields to the frozen v0.1 show format. Every report embeds
those inputs, `pyrafx-fallout-v1` and a decision-support disclaimer. The
reported envelope is an axis-aligned bound of simulated impacts expanded only
by the caller-supplied margin.

**Why.** Aerodynamic properties, measured wind and acceptable margins are
evidence and policy, not universal facts. Hiding defaults would make a report
look more authoritative than its inputs warrant. Versioned, serialized
assumptions keep results reproducible while leaving later OpenPyroDB and
regulatory-policy integrations room to provide reviewed values.

## ADR-009 — A safety plan can block or request human review, never approve

**Decision.** M3-C lives in `pyrafx-safety`, outside both the frozen show
model and the physical kernel. It first requires a semantically valid
document, simulates every cue, applies the fallout work and impact limits to
the whole show, then compares each buffered envelope with declared `fallout`,
`audience`, `firing` and `exclusion` polygons. Reports embed all assumptions,
the SHA-256 of the canonical source document, the complete per-cue fallout
results, stable `S001`–`S009` findings, explicit limitations and mandatory
human actions. Outputs are deterministic canonical JSON or deterministic
Markdown; no wall-clock field is permitted. The source fingerprint binds the
analysis to exact input bytes after canonicalization but is not an M5 seal or
signature.

The only dispositions are `blocked` and `ready_for_human_review`. Polygon
boundaries are inclusive for public-intersection checks. An envelope must fit
inside one complete fallout/exclusion polygon; the planner does not infer a
union. Invalid or excessive polygon geometry is rejected before quadratic
edge checks, and checked integer arithmetic is used throughout.

**Why.** A software `approved` verdict would falsely merge simplified physics,
site measurements, changing weather, product evidence, operating procedures
and jurisdiction-specific law. Separating analysis from approval preserves a
useful automated gate without manufacturing authority the tool does not have.
See [`safety-plan.md`](safety-plan.md) for the report contract.

## What is deliberately NOT here

* No frame renderer and no GUI (proprietary Studio, separate repo).
* No terrain, collision, regulatory-distance lookup or automated regulatory
  approval. M3-C only produces decision-support safety plans.
* No hardware control of any kind — see `docs/safety-contract.md`.
* No vendor import/export dialects (plugins, M5).
