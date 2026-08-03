# Security Policy

## Scope

PyraFX v0.1 is design and simulation software with **no hardware control
capability** (see `docs/safety-contract.md`). Security issues include:

* non-deterministic serialization or validation results;
* lossy handling of foreign data (violating the format contract);
* panics or memory safety issues on hostile/malformed input;
* supply-chain issues in the build or release pipeline.

Safety-relevant validation defects (e.g. a missed channel collision) are
treated as security issues.

## Reporting

Please report vulnerabilities privately to **security@menezis.com**
(or contact@menezis.com). Do not open a public issue for a vulnerability.

We aim to acknowledge within 72 hours and to ship a fix or a mitigation
within 14 days for critical issues.

## Supported versions

| Version | Supported |
| ------- | --------- |
| 0.1.x   | ✅        |

## Out of scope

* Misuse of exported files by third-party firing systems.
* Physical pyrotechnic safety itself — PyraFX documents intent and supports
  verification; it does not certify shows. Ever.
