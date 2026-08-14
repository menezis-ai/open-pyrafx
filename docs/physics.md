# PyraFX deterministic physics and fallout

`pyrafx-physics` is the renderer-neutral simulation layer. M3-A converts
`launch`, `delay` and `burst` components into exact integer events. M3-B
propagates their particles through an explicit wind profile and quadratic
drag, finds flat-ground impacts and produces buffered horizontal envelopes.

The current identifiers are:

* ballistic events: **`pyrafx-ballistic-v1`**;
* fallout analysis: **`pyrafx-fallout-v1`**.

Consumers that cache events or reports must persist these identifiers.

## M3-A ballistic events

```rust
let simulation = pyrafx_physics::simulate_cue(&cue, &effect, &position)?;
```

The result contains one `ArticleSimulation` per `Cue::quantity`. Each article
contains component events in document order:

* `Launch`: shell state immediately after the declared launch velocity is
  oriented by cue tilt and azimuth;
* `Delay`: advances time and, after a launch, propagates the shell (it emits no
  event of its own);
* `Burst`: shell state plus stars in stable particle-index order.

`Smoke` and `Sound` remain renderer concerns in v1 and emit no physics event.
Launch trail counts are preserved but do not materialize particles or consume
random draws.

The ballistic kernel uses constant gravity:

```text
p(t) = p0 + v0·t − ½·g·t²
v(t) = v0 − g·t
g    = 9 807 mm/s², on the z axis only
```

All observable values use `.pyra` units: microseconds, millimeters,
millimeters per second and milli-degrees. Intermediate arithmetic is checked
`i128`; division rounds to nearest, with half values away from zero. Angles
use a 17-step integer CORDIC implementation in Q30.

## Deterministic random stream

Each physical article initializes ChaCha8 with `EffectDef.seed` and selects
the article index as its ChaCha stream number. There is no wall-clock or OS
entropy. A burst consumes random values in this order for every particle:

1. velocity magnitude (none for `constant`, one rejection-sampled draw for
   `uniform`, twelve 32-bit draws per attempt for `normal`);
2. isotropic direction, using integer Marsaglia sphere sampling.

The `normal` distribution uses the deterministic Irwin–Hall approximation
(the sum of twelve uniform draws), rejected outside ±3 sigma and clamped at
zero. The approximation and draw order belong to `pyrafx-ballistic-v1`; a
golden test locks the first complete particle vector for a known seed.

## M3-B wind, drag and ground impacts

M3-B does not change the frozen `.pyra` v0.1 schema. Atmospheric and policy
inputs are passed to the analysis and copied into its report:

```rust
let wind = WindProfile::new(vec![surface_layer, upper_layer])?;
let config = FalloutConfig::new(ground_altitude, horizontal_margin);
let report = analyze_fallout(
    &simulation,
    &wind,
    DragModel::Quadratic { terminal_velocity },
    config,
)?;
```

Wind layers use absolute site-frame altitude and horizontal east/north
velocity components. Values between layers are linearly interpolated; values
outside the profile are clamped to the nearest layer. This matches the
u-east/v-north component convention documented by
[NOAA](https://www.arl.noaa.gov/hysplit/cmapf-mapping-routines/using-the-emapf-functions-c/).

Quadratic drag uses velocity relative to the local wind:

```text
vrel   = vparticle − vwind(z)
adrag  = −g · |vrel| · vrel / Vt²
atotal = adrag + (0, 0, −g)
```

`Vt` is an explicit positive terminal velocity. This vector form generalizes
the terminal-velocity relation in NASA's
[flight equations with drag](https://www1.grc.nasa.gov/beginners-guide-to-aeronautics/flight-equations-with-drag/).
It keeps the combined density/shape/area/mass assumption visible without
pretending those values are known from the show document.

The integrator uses a fixed maximum step, velocities and positions scaled by
`10⁶`, trapezoidal position updates and checked `i128` arithmetic. Ground is a
horizontal plane; the exact crossing within the last step is linearly
interpolated. A particle beginning on the plane with upward velocity is also
treated as crossing if its first fixed step reaches or passes the plane, so a
small first arc cannot step through the ground unnoticed. Any overflow,
missing impact or exhausted work budget fails the whole report instead of
returning a partial envelope. Particle propagation
continues after the visual star lifetime because unlit material can still
fall; lifetime remains a renderer field, not a ground-impact cutoff.

## Buffered envelopes and audit trail

For every burst, `analyze_fallout` records every particle impact, its flight
time and integration work. It then computes tight axis-aligned observed bounds
and expands all four sides by `FalloutConfig::horizontal_margin`.

The buffer is explicit policy, not a built-in regulatory distance. It only
expands the simulated impact set; it does not automatically cover bad wind
measurements, an incorrect terminal velocity, terrain, manufacturing variance
or model error. Every `FalloutReport` therefore embeds:

* ballistic and fallout model identifiers;
* the complete wind profile and drag model;
* integration step, duration/work/impact limits and ground altitude;
* horizontal margin;
* a mandatory decision-support disclaimer.

## Resource and safety boundaries

M3-A rejects more than 10,000 articles, 1,000,000 component steps or
1,000,000 materialized burst particles before allocation. M3-B additionally
defaults to at most ten million integration steps and one million impacts per
report. Hosts can choose smaller explicit limits. The standalone atmospheric
propagator applies the same ten-million-step ceiling.

The current model omits terrain, vertical wind, changing air density,
collisions, debris shape changes, regulatory safety-distance lookup and
uncertainty propagation. Its output is **not** a certification, firing
instruction or proof that an area is safe. Those boundaries remain governed
by [`safety-contract.md`](safety-contract.md). M3-C consumes these explicit
reports for show-wide polygon checks; see [`safety-plan.md`](safety-plan.md).
