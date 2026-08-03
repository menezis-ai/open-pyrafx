# Contributing to PyraFX

Thanks for considering a contribution. PyraFX is an open standard first:
changes to the *format* (spec, schema, validation semantics) are discussed
in the open and versioned carefully. Changes to the *engine* follow normal
Rust practice.

## Ground rules

* **DCO sign-off.** Every commit must be signed off
  (`git commit -s`), certifying the [Developer Certificate of
  Origin](https://developercertificate.org/) v1.1.
* **Licensing.** Contributions to `crates/` are MPL-2.0; contributions to
  `docs/spec/`, `schemas/`, `fixtures/`, `examples/` are CC0. By submitting
  you agree to this split.
* **Signed commits** are the project policy (SSH via Secure Enclave). GitHub
  signature enforcement on `main` will be activated once the project's
  committer email is verified on the account.
* **Format changes start with the spec.** A PR touching validation
  semantics or the document model must update `docs/spec/v0.1.md` (or open
  `v0.2`) and regenerate the schema:
  `cargo run -p pyrafx-cli -- schema > schemas/v0.1/pyrafx.schema.json`.

## Development setup

```bash
git clone https://github.com/menezis-ai/open-pyrafx.git
cd open-pyrafx
cargo build --workspace
```

The toolchain is pinned by `rust-toolchain.toml` (Rust 1.95.0 with
rustfmt, clippy, llvm-tools-preview).

## Gates (all enforced in CI)

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo llvm-cov --workspace --fail-under-lines 80
```

Coverage below 80 % is not mergeable. Determinism tests (canonical
round-trip, schema drift, golden example) are not optional — they are the
format's promise.

## What to work on

The roadmap lives in `README.md`. Good first contributions: fixtures,
validation rules, documentation, export experiments (as external plugins).
