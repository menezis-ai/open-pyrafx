# PyraFX

**The open standard for pyrotechnic shows.**
*Compose, verify and prepare every show — no proprietary format, no vendor lock-in.*

[![CI](https://github.com/menezis-ai/open-pyrafx/actions/workflows/ci.yml/badge.svg)](https://github.com/menezis-ai/open-pyrafx/actions/workflows/ci.yml)
[![Format spec: CC0](https://img.shields.io/badge/spec-CC0-blue.svg)](docs/spec/v0.1.md)
[![Engine license: MPL-2.0](https://img.shields.io/badge/engine-MPL--2.0-orange.svg)](LICENSE)

---

PyraFX is two things:

1. **The PyraFX Show Format** (`.pyra`) — an open, versioned, deterministic
   JSON format for pyrotechnic shows. CC0: anyone, including competing
   products, can implement it without asking.
2. **The PyraFX engine** — a Rust workspace implementing the format:
   validation, canonical serialization, migrations, headless tooling.
   MPL-2.0: improvements to the engine flow back to everyone.

The commercial product built on top — **MenezisFX Studio** — is developed
separately by [Menezis SL](https://menezis.ai). It is not in this
repository and never will be.

> ⚠️ **Safety.** PyraFX designs and verifies shows. It never drives firing
> hardware. A simulation is not a certification. See
> [`docs/safety-contract.md`](docs/safety-contract.md).

## Quickstart

```bash
cargo install --path crates/pyrafx-cli

pyrafx validate examples/demo.pyra    # schema + semantic checks, exit 0/1/2
pyrafx inspect  examples/demo.pyra    # human summary (--json available)
pyrafx schema                         # print the v0.1 JSON Schema
pyrafx canonicalize show.pyra         # rewrite in canonical form
pyrafx diff show-a.pyra show-b.pyra   # identity-based show diff, exit 0/1/2
pyrafx export generic-csv show.pyra   # universal firing table (see docs/export-formats.md)
pyrafx safety-plan examples/demo.pyra --terminal-velocity-mm-s 20000 --margin-mm 10000
```

## The format in one minute

```json
{
  "format_version": "0.1",
  "show": { "id": "…uuid…", "name": "National Day", "duration": 1200000000 },
  "cues": [
    {
      "id": "…uuid…",
      "track_id": "…", "effect_id": "…", "position_id": "…",
      "time": 5000000, "quantity": 1, "tilt": 15000, "azimuth": 90000
    }
  ]
}
```

* Time is integer **microseconds**. Distances are integer **millimeters**.
  Angles are integer **milli-degrees**. **Zero floats** — a show hashes and
  simulates identically on every machine.
* Effects are **parametric component graphs** (`launch → delay → burst`),
  with the PRNG **seed stored in the file**: same document, same
  choreography.
* Unknown fields are **preserved losslessly** — foreign data survives a
  round-trip through PyraFX tooling.
* Full contract: [`docs/spec/v0.1.md`](docs/spec/v0.1.md).

## Repository layout

| Path                     | What                                             | License |
| ------------------------ | ------------------------------------------------ | ------- |
| `docs/spec/`, `schemas/`, `fixtures/` | The format itself (spec, JSON Schema, test files) | **CC0** |
| `crates/`                | The engine (Rust workspace)                      | **MPL-2.0** |
| `examples/`              | Example shows                                    | CC0 |

```
crates/
├── pyrafx-core/        # SI primitives (Micros, Millimeters, …), Id — no floats
├── pyrafx-model/       # v0.1 entities, canonical serde, migrations, schema
├── pyrafx-validation/  # semantic rules E001–E007 / W001–W007 (collision matrix)
├── pyrafx-diff/        # identity-based show diff
├── pyrafx-export/      # vendor-neutral exporters (generic-csv)
├── pyrafx-evidence/    # OpenPyroDB: sourced assertions, reviews, deterministic resolve
├── pyrafx-identity/    # OpenPyroDB: certified types, products, GTIN variants, lots
├── pyrafx-physics/     # deterministic ballistics + wind/drag fallout envelopes
├── pyrafx-safety/      # show-wide zone checks + reproducible JSON/Markdown plans
└── pyrafx-cli/         # validate / inspect / canonicalize / schema / diff / export / safety-plan
```

## Development

```bash
cargo build --workspace
cargo test  --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo llvm-cov --workspace --fail-under-lines 80
```

CI enforces fmt, clippy, tests on Ubuntu/Windows/macOS, and ≥ 80 % line
coverage. The committed JSON Schema is drift-tested against the Rust model.

## Roadmap

* **M0/M1 — done**: format v0.1, engine, `pyrafx validate/inspect/schema`.
* **M2 — done**: `pyrafx diff`, generic CSV export, channel-collision matrix
  (W004–W007), OpenPyroDB foundations (evidence + identity layers,
  `docs/openpyrodb.md`). Scoring (`pyrafx-scoring`) comes after the
  registry connectors.
* **M3 — done**: deterministic parametric physics, wind/drag fallout
  envelopes and one-click safety plans (M3-A/M3-B/M3-C; see
  [`docs/physics.md`](docs/physics.md) and
  [`docs/safety-plan.md`](docs/safety-plan.md)).
* **M4**: MenezisFX Studio (commercial, separate repository).
* **M5**: `pyrafx seal` (SHA-256 manifest, Ed25519), sandboxed WASM
  import/export plugins, passive timecode listening (LTC/sACN).

## Contributing

See [`CONTRIBUTING.md`](CONTRIBUTING.md). By contributing you agree to the
DCO sign-off and to the dual CC0/MPL-2.0 licensing of your contribution.

---

*PyraFX is maintained by [Menezis SL](https://menezis.ai) —
contact@menezis.com.*
