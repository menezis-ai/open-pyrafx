# PyraFX deterministic physics kernel

`pyrafx-physics` is the M3-A renderer-neutral simulation layer. It converts
the ordered `launch`, `delay` and `burst` components of one cue into exact
integer events. A desktop renderer, a web preview or a test runner can consume
the same events without making the file format depend on a graphics engine.

The current model identifier is **`pyrafx-ballistic-v1`**. Consumers that
cache events should persist this identifier next to them.

## Public contract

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
Launch trail counts are preserved on the launch event but do not materialize
particles or consume random draws.

## Equations and units

All observable values use the units already defined by `.pyra`: microseconds,
millimeters, millimeters per second and milli-degrees. The site frame is x east,
y north, z up; azimuth is clockwise from north and tilt is measured from
vertical.

The shell and each star use constant gravity:

```text
p(t) = p0 + v0·t − ½·g·t²
v(t) = v0 − g·t
g    = 9 807 mm/s², on the z axis only
```

Intermediate arithmetic is checked `i128`. Division rounds to nearest, with
half values away from zero. Results that do not fit the format's integer units
return `PhysicsError::ArithmeticOverflow`; they never wrap or silently
saturate. Angles use a 17-step integer CORDIC implementation in Q30.

## Deterministic random stream

Each physical article initializes ChaCha8 with `EffectDef.seed` and selects
the article index as its ChaCha stream number. There is no wall-clock or OS
entropy. A burst consumes random values in this order for every particle:

1. velocity magnitude (none for `constant`, one rejection-sampled draw for
   `uniform`, twelve 32-bit draws per attempt for `normal`);
2. isotropic direction, using integer Marsaglia sphere sampling.

The `normal` distribution uses the deterministic Irwin–Hall approximation
(the sum of twelve uniform draws), rejected outside ±3 sigma and clamped at
zero because a magnitude cannot be negative. This approximation and the draw
order are part of `pyrafx-ballistic-v1`. A golden test locks the first complete
particle vector for a known seed.

Changing equations, constants, rounding, PRNG, stream selection or draw order
requires a new model identifier. Refactors that preserve all golden results do
not.

## Resource and safety boundaries

`simulate_cue` rejects more than 10,000 articles, 1,000,000 component steps
or 1,000,000 materialized burst particles before allocating.
`simulate_cue_with_limits` lets hosts choose smaller limits.

This kernel deliberately omits aerodynamic drag, wind, terrain, collisions,
debris and regulatory safety margins. Its output supports deterministic
choreography previews; it is **not** a fallout model, safety distance,
certification or firing instruction. Those boundaries remain governed by
[`safety-contract.md`](safety-contract.md).
