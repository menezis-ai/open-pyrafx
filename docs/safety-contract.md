# PyraFX Safety Contract

*This document is normative for every tool in the PyraFX ecosystem.*

## 1. PyraFX never fires

Version 0.1 of the format and its tooling are for **design, simulation,
inventory, verification and documentation**. Nothing in this repository may
transmit firing commands to pyrotechnic hardware.

Firing-system exports produce **inspectable files only** (CSV, vendor
formats), always accompanied by a human-readable summary: cue count, channel
collisions, unknown values, adapter version, content hash.

Any future real-time or hardware-adjacent capability (e.g. passive timecode
listening for rehearsal synchronization) must live in a **separate
component**, be **explicitly activated**, and be **audited** before merge.
Passive listening is the ceiling: the software may synchronize its display
to an external clock, it may never emit a control signal.

## 2. A simulation is not a certification

A convincing 3D render proves nothing about the safety of a real show.
PyraFX tools must say so. Safety computations (fallout cones, wind drift,
safety distances) are:

* based on **documented, simplified physical models**;
* computed with **conservative margins**;
* versioned as **safety rules** (ruleset name and version embedded in every
  report), so a report can be reproduced and audited years later;
* always labelled as decision-support, never as regulatory approval.

The safety plan a prefecture receives is generated *from* the show data, but
it is validated *by a qualified human*. The software assists; it does not
certify. The M3-C implementation exposes only `blocked` and
`ready_for_human_review` dispositions and lists everything it did not verify;
see [`safety-plan.md`](safety-plan.md).

## 3. Integrity of the show file

A show that was simulated and approved must be provably the show that is
fired. The canonical form (spec §6) exists so that a document has a stable
cryptographic identity. The sealing roadmap:

* **M5 (planned):** `pyrafx seal` — manifest containing the SHA-256 of the
  canonical document, the channel table hash, the safety ruleset version
  and the tool version, with an optional Ed25519 signature.
* **Commercial tier (planned):** qualified timestamp anchoring (eIDAS) of
  the seal manifest through a QTSP. Seals provide verifiable elements of
  integrity, traceability and chronology; admissibility and probative
  value always depend on context, chain of custody and jurisdiction.

Until those land, `sha256sum show.pyra` on a canonical file already gives a
reproducible fingerprint.

## 4. Data honesty

Validation must prefer false positives over false negatives. Unknown fields
are preserved, never silently dropped (spec §7). Exports must list what was
*lost* in translation, not hide it.

## 5. Responsible disclosure

Security vulnerabilities are handled per `SECURITY.md`. Safety-relevant
defects (wrong validation verdicts, non-deterministic serialization) are
treated as security issues.
