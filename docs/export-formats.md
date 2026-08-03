# PyraFX export dialects

**License of this document: CC0 1.0 Universal**

The `.pyra` format is vendor-neutral (spec §1.5). Firing-system dialects
live in the `pyrafx-export` crate, behind the `Exporter` trait. This
document is the contract of the reference dialect; vendor dialects added
later (M5 plugins) get their own section here.

## `generic-csv` (reference dialect)

A flat firing table any console importer or spreadsheet can consume.

**Bytes.** UTF-8 without BOM, **LF** line endings (including the final
row), no trailing blank line. The output is byte-deterministic: same
document ⇒ same bytes, on every machine.

**Escaping.** RFC 4180: a cell containing `,`, `"`, `\n` or `\r` is
wrapped in double quotes; inner double quotes are doubled.

**Rows.** One row per `(cue, wired channel)` pair:

* a cue wired to several channels produces one row per channel;
* a cue without channel assignment produces one row with empty
  `device`/`channel` (the design is exportable before addressing);
* references that do not resolve render as empty cells — semantic
  validation is `pyrafx validate`'s job, the exporter stays tolerant.

**Ordering.** Rows are sorted by `(time_us, position, cue id, channel)`
with numeric comparison; `index` is assigned **after** sorting, 1-based.

**Columns.**

| Column         | Content                                                    |
| -------------- | ---------------------------------------------------------- |
| `index`        | 1-based row number, after sorting                          |
| `time_us`      | Firing time in microseconds from show start                |
| `position`     | Position name (empty if unresolvable)                      |
| `effect`       | Effect definition name                                     |
| `product`      | Product name (empty when the cue has no product)           |
| `caliber_mm`   | Product caliber in millimeters                             |
| `quantity`     | Articles fired simultaneously                              |
| `device`       | Firing device name (empty when unwired)                    |
| `channel`      | Channel index on the device (empty when unwired)           |
| `tilt_mdeg`    | Tilt from vertical, milli-degrees                          |
| `azimuth_mdeg` | Firing azimuth, milli-degrees                              |
| `notes`        | Free-form cue annotation                                   |

The header row is exactly:

```
index,time_us,position,effect,product,caliber_mm,quantity,device,channel,tilt_mdeg,azimuth_mdeg,notes
```

A golden export of `examples/demo.pyra` is committed at
`examples/demo.csv` and enforced byte-for-byte by the test suite.

**Safety boundary.** This CSV is a *design artifact* for rehearsal,
inventory and review. Feeding it to firing hardware requires a separate,
audited, explicitly activated component — see
[`safety-contract.md`](safety-contract.md), which is normative.
