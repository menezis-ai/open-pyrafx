# Canonicalization conformance vectors

**License: CC0 1.0 Universal** (like every artifact of the format itself).

These vectors are the byte-level contract of the PyraFX canonical form
(`docs/spec/v0.1.md` §6). They exist so that a second, independent
implementation can prove interoperability without reading the Rust
reference implementation: same input bytes ⇒ same canonical bytes ⇒ same
SHA-256, and same accept/reject decisions.

**They are normative.** An implementation that disagrees with any vector
is non-conforming, whatever its internal logic.

## Manifest format (`vectors.json`)

Each entry in `vectors` has:

| Field            | Meaning                                                        |
| ---------------- | -------------------------------------------------------------- |
| `name`           | Stable vector identifier                                        |
| `input`          | Input file, read as raw bytes                                   |
| `expect`         | `accept` or `reject`                                            |
| `canonical`      | (accept) file holding the exact expected canonical bytes        |
| `sha256`         | (accept) lowercase hex SHA-256 of the canonical bytes           |
| `error_contains` | (reject) substring of the reference diagnostic — *indicative*, the normative fact is the rejection itself |
| `why`            | Human note on what the vector locks                             |

For `accept` vectors, a conforming implementation must additionally reach a
fixpoint: canonicalizing the canonical bytes must reproduce them unchanged.

The reference implementation runs every vector in
`crates/pyrafx-model/tests/conformance.rs`; CI fails on any divergence.

## What the current vectors lock

* member-name sorting at every depth (extensions included);
* NFC normalization of strings *and* member names;
* exact string escaping (C0 controls, short forms, literal DEL / solidus /
  non-ASCII);
* minimal decimal integers at the `u64` / `i64` boundaries;
* rejection of duplicate member names — byte-identical, escape-decoded
  (`name` vs `na\u006de`) and NFC-colliding (U+0065 U+0301 vs U+00E9);
* rejection of `-0`, floats, out-of-range integers and a leading BOM.

Unicode note: NFC normalization currently follows the Unicode tables of the
reference implementation's `unicode-normalization` crate. A pinned Unicode
profile will be specified before the format leaves its release-candidate
phase; vectors exercising version-sensitive codepoints will land with it.
