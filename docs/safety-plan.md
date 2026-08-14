# Deterministic safety plans

M3-C turns every cue in one valid `.pyra` document into a reproducible,
show-wide decision-support report. It combines `pyrafx-ballistic-v1`,
`pyrafx-fallout-v1` and the stable `pyrafx-safety-plan-v1` zone rules.

It does **not** calculate a universal legal distance or approve a show. A
report can only be `blocked` or `ready_for_human_review`.

## Command line

Terminal velocity and horizontal margin are required because they are
evidence and policy inputs, not safe universal defaults:

```bash
pyrafx safety-plan examples/demo.pyra \
  --terminal-velocity-mm-s 20000 \
  --margin-mm 10000 \
  --wind-east-mm-s 0 \
  --wind-north-mm-s 0 \
  --ground-altitude-mm 0 \
  --format markdown \
  --output safety-plan.md
```

Use `--format json` for canonical, NFC-normalized JSON with sorted object
keys. Omit `--output` to write to standard output. Exit code `0` means the
report reached `ready_for_human_review`; `1` means the source document or plan
is blocked; `2` means parsing, I/O, invalid model inputs or computation failed.
A blocked report is still written so its findings can be reviewed.

The CLI currently accepts one constant horizontal wind layer. Library users
can pass a complete altitude-stratified `WindProfile` to
`generate_safety_plan`.

## Deterministic workflow

The planner:

1. rejects any semantic-validation error and retains source warnings;
2. validates all safety polygons before intersection work;
3. simulates cues in document order;
4. applies the configured impact and integration budgets across the complete
   show, not independently to each cue;
5. consolidates buffered burst envelopes per cue and across the show;
6. checks declared site zones and emits stable findings;
7. binds the report to the SHA-256 of the complete canonical source document;
8. serializes assumptions, full fallout evidence, findings, limitations and
   mandatory human actions without a clock or generated-at field.

The source hash identifies the analyzed canonical show but is not a signature,
timestamp or M5 seal.

Safety polygons are limited to 2,048 vertices each. Consecutive duplicate
vertices, zero area, self-intersection and non-adjacent edge contact are
rejected. Audience contact is boundary-inclusive. Containment is conservative:
each cue envelope must fit in one complete polygon; separate polygons are not
silently treated as a union.

## Finding rules

| Code | Severity | Meaning |
| --- | --- | --- |
| `S001` | error | No fallout zone is declared. |
| `S002` | error | A buffered cue envelope is outside every single fallout zone. |
| `S003` | error | A buffered cue envelope intersects or touches an audience zone. |
| `S004` | warning | No audience zone is declared, so public separation cannot be checked. |
| `S005` | warning | No firing zone is declared. |
| `S006` | error | A firing position is outside every firing zone. |
| `S007` | warning | No exclusion zone is declared. |
| `S008` | error | A buffered cue envelope is outside every single exclusion zone. |
| `S009` | error | The show produced no buffered fallout envelope to assess. |

Any error produces `blocked`. Warnings alone can produce
`ready_for_human_review`, which still requires every human action embedded in
the report.

## Legal and operational boundary

The report deliberately does not infer statutory distances, terrain,
buildings, obstacles, article failure modes, product instructions, measured
site boundaries, changing conditions or competent-authority acceptance.

For France, the official 31 May 2010 regulation places firing-zone distance
calculations under the responsibility of the person implementing the show and
requires the public to be excluded from that zone
([Legifrance, article 23](https://www.legifrance.gouv.fr/jorf/id/JORFTEXT000022289459/)).
The regulatory dossier also covers matters such as the site plan, water
points, emergency reception/access, risk-reduction measures and insurance
([current consolidated text](https://www.legifrance.gouv.fr/loda/id/LEGITEXT000022291017/2024-02-05)).
Those obligations illustrate why the report lists operational omissions and
stops at human review. The qualified responsible person must verify the law
and authority requirements applicable at the place and date of the show.
