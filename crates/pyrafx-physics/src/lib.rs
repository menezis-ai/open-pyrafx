//! Deterministic ballistic kernel for PyraFX effect simulations.
//!
//! This crate turns an effect's ordered `launch → delay → burst` components
//! into renderer-neutral events. All observable calculations use integer or
//! fixed-point arithmetic, and all random draws come from ChaCha8 seeded by
//! [`EffectDef::seed`](pyrafx_model::EffectDef::seed). It never reads ambient
//! entropy, a clock, or platform-specific state.
//!
//! The ballistic event model is intentionally small. The optional M3-B
//! fallout layer adds explicit wind profiles, quadratic drag and a flat ground
//! crossing, but still no terrain or collision detection. It supports
//! decision-support previews; it is not a certification.

use pyrafx_core::{Id, Micros, MilliDegrees, Millimeters, MmPerSec};
use pyrafx_model::{
    Color, Cue, EffectComponent, EffectDef, Point3, Position, VelocityDistribution,
};
use rand_chacha::{
    ChaCha8Rng,
    rand_core::{RngCore, SeedableRng},
};
use serde::Serialize;
use thiserror::Error;

mod fallout;

pub use fallout::{
    Bounds2, BufferedEnvelope, BurstFallout, DragModel, FALLOUT_DISCLAIMER,
    FALLOUT_RULESET_VERSION, FalloutConfig, FalloutError, FalloutReport, Impact, WindLayer,
    WindProfile, WindVelocity, analyze_fallout, propagate_in_atmosphere, validate_fallout_inputs,
};

/// Stable identifier of the equations and random-draw order implemented here.
///
/// Consumers should persist this value with cached render events. Any future
/// change that can alter an observable event must introduce a new identifier.
pub const MODEL_VERSION: &str = "pyrafx-ballistic-v1";

/// Constant gravitational acceleration used by the v1 model, in mm/s².
pub const GRAVITY_MM_PER_SEC2: i64 = 9_807;

const MICROS_PER_SECOND: i128 = 1_000_000;
const MICROS_SQUARED_PER_SECOND_SQUARED: i128 = 1_000_000_000_000;
const Q30_ONE: i64 = 1_i64 << 30;
const NORMAL_SCALE: i128 = 1_i128 << 32;
const NORMAL_TRUNCATION_SIGMAS: i128 = 3;

/// Default upper bounds applied before any simulation allocation.
pub const DEFAULT_LIMITS: SimulationLimits = SimulationLimits {
    max_articles: 10_000,
    max_component_steps: 1_000_000,
    max_particles: 1_000_000,
};

/// Resource limits for one cue simulation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SimulationLimits {
    /// Maximum number of simultaneous articles accepted from `Cue::quantity`.
    pub max_articles: u32,
    /// Maximum component evaluations across every article.
    pub max_component_steps: u64,
    /// Maximum total number of burst particles across every article.
    pub max_particles: u64,
}

impl Default for SimulationLimits {
    fn default() -> Self {
        DEFAULT_LIMITS
    }
}

/// A velocity vector in the document's x-east/y-north/z-up frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Velocity3 {
    /// East-west component, positive east.
    pub x: MmPerSec,
    /// North-south component, positive north.
    pub y: MmPerSec,
    /// Vertical component, positive up.
    pub z: MmPerSec,
}

impl Velocity3 {
    /// The stationary vector.
    pub const ZERO: Self = Self {
        x: MmPerSec::ZERO,
        y: MmPerSec::ZERO,
        z: MmPerSec::ZERO,
    };
}

/// Position and velocity at one absolute show time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct BallisticState {
    /// Absolute offset from show start.
    pub at: Micros,
    /// Position in the show site frame.
    pub position: Point3,
    /// Instantaneous velocity.
    pub velocity: Velocity3,
}

/// One burst particle at its creation instant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Particle {
    /// Stable zero-based index within this burst.
    pub index: u32,
    /// Initial particle state. Its time and position equal the burst state.
    pub state: BallisticState,
    /// Particle lifetime declared by the effect.
    pub lifetime: Micros,
    /// Optional render color declared by the effect.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<Color>,
}

/// A renderer-neutral event emitted from an effect component.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PhysicsEvent {
    /// A launch starts or replaces the shell's ballistic velocity.
    Launch {
        /// Shell state immediately after launch.
        state: BallisticState,
        /// Requested trail particle count; trail materialization is left to
        /// renderers and does not consume the deterministic random stream.
        #[serde(skip_serializing_if = "Option::is_none")]
        trail_particles: Option<u32>,
    },
    /// A burst creates stars around the current shell state.
    Burst {
        /// Shell state at the burst instant.
        state: BallisticState,
        /// Stars in stable index order.
        particles: Vec<Particle>,
    },
}

/// Events produced for one physical article in a cue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArticleSimulation {
    /// Stable zero-based article index within `Cue::quantity`.
    pub article_index: u32,
    /// Component events in document order.
    pub events: Vec<PhysicsEvent>,
}

/// Complete deterministic result for one cue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CueSimulation {
    /// Physics model identifier required for cache and report provenance.
    pub model: &'static str,
    /// Simulated cue.
    pub cue_id: Id,
    /// Effect used by the cue.
    pub effect_id: Id,
    /// Effect seed used to initialize ChaCha8.
    pub seed: u64,
    /// One result per requested article, in stable index order.
    pub articles: Vec<ArticleSimulation>,
}

impl CueSimulation {
    /// Counts particles emitted by every burst with checked arithmetic.
    ///
    /// This is also the number of impacts a complete fallout report must
    /// materialize for the simulation.
    pub fn burst_particle_count(&self) -> Result<u64, PhysicsError> {
        self.articles
            .iter()
            .flat_map(|article| &article.events)
            .try_fold(0_u64, |total, event| {
                let count = match event {
                    PhysicsEvent::Burst { particles, .. } => u64::try_from(particles.len())
                        .map_err(|_| PhysicsError::ArithmeticOverflow {
                            operation: "burst particle count",
                        })?,
                    PhysicsEvent::Launch { .. } => 0,
                };
                total
                    .checked_add(count)
                    .ok_or(PhysicsError::ArithmeticOverflow {
                        operation: "burst particle count",
                    })
            })
    }
}

/// Failures reported without panicking or silently saturating values.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum PhysicsError {
    /// The caller supplied an effect or position that does not match the cue.
    #[error("cue references {kind} {expected}, but {actual} was supplied")]
    ReferenceMismatch {
        /// Referenced entity kind.
        kind: &'static str,
        /// Identifier carried by the cue.
        expected: Id,
        /// Identifier supplied to the simulation.
        actual: Id,
    },
    /// An effect contains a value outside the v1 physics model's domain.
    #[error("invalid {parameter} in effect component {component_index}: {reason}")]
    InvalidParameter {
        /// Zero-based component index.
        component_index: usize,
        /// Parameter name.
        parameter: &'static str,
        /// Human-readable reason.
        reason: &'static str,
    },
    /// A cue value is outside the v1 simulation domain.
    #[error("invalid cue {parameter}: {reason}")]
    InvalidCue {
        /// Parameter name.
        parameter: &'static str,
        /// Human-readable reason.
        reason: &'static str,
    },
    /// A configured allocation limit was exceeded.
    #[error("simulation {resource} limit exceeded: requested {requested}, limit {limit}")]
    LimitExceeded {
        /// Limited resource name.
        resource: &'static str,
        /// Requested count.
        requested: u64,
        /// Configured maximum.
        limit: u64,
    },
    /// An integer calculation exceeded its representable result domain.
    #[error("integer overflow in {operation}")]
    ArithmeticOverflow {
        /// Calculation that overflowed.
        operation: &'static str,
    },
}

/// Simulates one cue using [`DEFAULT_LIMITS`].
///
/// Every article gets a distinct ChaCha8 stream number while sharing the
/// effect seed. Re-running with equal inputs returns byte-for-byte equal
/// serialized events.
pub fn simulate_cue(
    cue: &Cue,
    effect: &EffectDef,
    position: &Position,
) -> Result<CueSimulation, PhysicsError> {
    simulate_cue_with_limits(cue, effect, position, DEFAULT_LIMITS)
}

/// Simulates one cue with explicit allocation limits.
pub fn simulate_cue_with_limits(
    cue: &Cue,
    effect: &EffectDef,
    position: &Position,
    limits: SimulationLimits,
) -> Result<CueSimulation, PhysicsError> {
    validate_inputs(cue, effect, position, limits)?;

    let mut articles = Vec::with_capacity(cue.quantity as usize);
    for article_index in 0..cue.quantity {
        let mut rng = ChaCha8Rng::seed_from_u64(effect.seed);
        rng.set_stream(u64::from(article_index));
        articles.push(simulate_article(
            article_index,
            cue,
            effect,
            position,
            &mut rng,
        )?);
    }

    Ok(CueSimulation {
        model: MODEL_VERSION,
        cue_id: cue.id,
        effect_id: effect.id,
        seed: effect.seed,
        articles,
    })
}

/// Propagates a ballistic state under v1 constant gravity.
///
/// Division rounds to nearest with half values away from zero. All
/// intermediate calculations are checked `i128`; unrepresentable results are
/// rejected rather than wrapped or saturated.
pub fn propagate(state: BallisticState, elapsed: Micros) -> Result<BallisticState, PhysicsError> {
    let elapsed_us = i128::from(elapsed.get());
    let at = state
        .at
        .get()
        .checked_add(elapsed.get())
        .map(Micros::new)
        .ok_or(PhysicsError::ArithmeticOverflow {
            operation: "ballistic time",
        })?;

    let x = translated_axis(state.position.x, state.velocity.x, elapsed_us, 0)?;
    let y = translated_axis(state.position.y, state.velocity.y, elapsed_us, 0)?;
    let z = translated_axis(
        state.position.z,
        state.velocity.z,
        elapsed_us,
        GRAVITY_MM_PER_SEC2,
    )?;

    let gravity_delta = checked_mul(
        i128::from(GRAVITY_MM_PER_SEC2),
        elapsed_us,
        "gravity velocity",
    )?;
    let gravity_delta = rounded_div(gravity_delta, MICROS_PER_SECOND);
    let velocity_z = checked_i64(
        i128::from(state.velocity.z.get()) - gravity_delta,
        "vertical velocity",
    )?;

    Ok(BallisticState {
        at,
        position: Point3 { x, y, z },
        velocity: Velocity3 {
            x: state.velocity.x,
            y: state.velocity.y,
            z: MmPerSec::new(velocity_z),
        },
    })
}

fn validate_inputs(
    cue: &Cue,
    effect: &EffectDef,
    position: &Position,
    limits: SimulationLimits,
) -> Result<(), PhysicsError> {
    if cue.effect_id != effect.id {
        return Err(PhysicsError::ReferenceMismatch {
            kind: "effect",
            expected: cue.effect_id,
            actual: effect.id,
        });
    }
    if cue.position_id != position.id {
        return Err(PhysicsError::ReferenceMismatch {
            kind: "position",
            expected: cue.position_id,
            actual: position.id,
        });
    }
    if cue.quantity == 0 {
        return Err(PhysicsError::InvalidCue {
            parameter: "quantity",
            reason: "must be at least one",
        });
    }
    if cue.quantity > limits.max_articles {
        return Err(PhysicsError::LimitExceeded {
            resource: "article",
            requested: u64::from(cue.quantity),
            limit: u64::from(limits.max_articles),
        });
    }

    let component_steps = u64::try_from(effect.components.len())
        .ok()
        .and_then(|count| count.checked_mul(u64::from(cue.quantity)))
        .ok_or(PhysicsError::ArithmeticOverflow {
            operation: "component step count",
        })?;
    if component_steps > limits.max_component_steps {
        return Err(PhysicsError::LimitExceeded {
            resource: "component step",
            requested: component_steps,
            limit: limits.max_component_steps,
        });
    }

    let particles_per_article = effect
        .components
        .iter()
        .try_fold(0_u64, |total, component| {
            let count = match component {
                EffectComponent::Burst { particle_count, .. } => u64::from(*particle_count),
                _ => 0,
            };
            total
                .checked_add(count)
                .ok_or(PhysicsError::ArithmeticOverflow {
                    operation: "particle count",
                })
        })?;
    let particle_count = particles_per_article
        .checked_mul(u64::from(cue.quantity))
        .ok_or(PhysicsError::ArithmeticOverflow {
            operation: "particle count",
        })?;
    if particle_count > limits.max_particles {
        return Err(PhysicsError::LimitExceeded {
            resource: "particle",
            requested: particle_count,
            limit: limits.max_particles,
        });
    }

    for (component_index, component) in effect.components.iter().enumerate() {
        match component {
            EffectComponent::Launch { velocity, .. } if velocity.get() < 0 => {
                return Err(invalid(
                    component_index,
                    "launch velocity",
                    "must be non-negative",
                ));
            }
            EffectComponent::Burst { velocity, .. } => {
                validate_distribution(component_index, *velocity)?;
            }
            _ => {}
        }
    }
    Ok(())
}

fn validate_distribution(
    component_index: usize,
    distribution: VelocityDistribution,
) -> Result<(), PhysicsError> {
    match distribution {
        VelocityDistribution::Constant { value } if value.get() < 0 => Err(invalid(
            component_index,
            "burst velocity",
            "must be non-negative",
        )),
        VelocityDistribution::Uniform { min, max } if min.get() < 0 || max.get() < min.get() => {
            Err(invalid(
                component_index,
                "uniform velocity",
                "requires 0 <= min <= max",
            ))
        }
        VelocityDistribution::Normal { mean, sigma } if mean.get() < 0 || sigma.get() < 0 => {
            Err(invalid(
                component_index,
                "normal velocity",
                "mean and sigma must be non-negative",
            ))
        }
        _ => Ok(()),
    }
}

const fn invalid(
    component_index: usize,
    parameter: &'static str,
    reason: &'static str,
) -> PhysicsError {
    PhysicsError::InvalidParameter {
        component_index,
        parameter,
        reason,
    }
}

fn simulate_article(
    article_index: u32,
    cue: &Cue,
    effect: &EffectDef,
    position: &Position,
    rng: &mut ChaCha8Rng,
) -> Result<ArticleSimulation, PhysicsError> {
    let mut shell = BallisticState {
        at: cue.time,
        position: position.coordinates,
        velocity: Velocity3::ZERO,
    };
    let mut in_flight = false;
    let mut events = Vec::new();

    for component in &effect.components {
        match component {
            EffectComponent::Launch {
                velocity,
                trail_particles,
            } => {
                shell.velocity = oriented_velocity(*velocity, cue.tilt, cue.azimuth)?;
                in_flight = true;
                events.push(PhysicsEvent::Launch {
                    state: shell,
                    trail_particles: *trail_particles,
                });
            }
            EffectComponent::Delay { duration } => {
                if in_flight {
                    shell = propagate(shell, *duration)?;
                } else {
                    shell.at = shell.at.checked_add(*duration).map_err(|_| {
                        PhysicsError::ArithmeticOverflow {
                            operation: "idle delay time",
                        }
                    })?;
                }
            }
            EffectComponent::Burst {
                particle_count,
                velocity,
                lifetime,
                star_color,
            } => {
                let mut particles = Vec::with_capacity(*particle_count as usize);
                for index in 0..*particle_count {
                    let speed = sample_velocity(rng, *velocity);
                    let radial = radial_velocity(rng, speed)?;
                    let particle_velocity = add_velocity(shell.velocity, radial)?;
                    particles.push(Particle {
                        index,
                        state: BallisticState {
                            at: shell.at,
                            position: shell.position,
                            velocity: particle_velocity,
                        },
                        lifetime: *lifetime,
                        color: *star_color,
                    });
                }
                events.push(PhysicsEvent::Burst {
                    state: shell,
                    particles,
                });
            }
            EffectComponent::Smoke { .. } | EffectComponent::Sound { .. } => {}
        }
    }

    Ok(ArticleSimulation {
        article_index,
        events,
    })
}

fn oriented_velocity(
    speed: MmPerSec,
    tilt: MilliDegrees,
    azimuth: MilliDegrees,
) -> Result<Velocity3, PhysicsError> {
    let (tilt_sin, tilt_cos) = sin_cos_q30(tilt.get());
    let (azimuth_sin, azimuth_cos) = sin_cos_q30(azimuth.normalized_azimuth().get());
    let horizontal = scale_q30(speed.get(), tilt_sin, "launch horizontal velocity")?;
    let x = scale_q30(horizontal, azimuth_sin, "launch east velocity")?;
    let y = scale_q30(horizontal, azimuth_cos, "launch north velocity")?;
    let z = scale_q30(speed.get(), tilt_cos, "launch vertical velocity")?;
    Ok(Velocity3 {
        x: MmPerSec::new(x),
        y: MmPerSec::new(y),
        z: MmPerSec::new(z),
    })
}

fn translated_axis(
    position: Millimeters,
    velocity: MmPerSec,
    elapsed_us: i128,
    acceleration_down: i64,
) -> Result<Millimeters, PhysicsError> {
    let linear = checked_mul(
        i128::from(velocity.get()),
        elapsed_us,
        "linear displacement",
    )?;
    let linear = rounded_div(linear, MICROS_PER_SECOND);

    let elapsed_squared = checked_mul(elapsed_us, elapsed_us, "elapsed time squared")?;
    let acceleration = checked_mul(
        i128::from(acceleration_down),
        elapsed_squared,
        "gravity displacement",
    )?;
    let acceleration = rounded_div(acceleration, 2 * MICROS_SQUARED_PER_SECOND_SQUARED);
    let result = i128::from(position.get())
        .checked_add(linear)
        .and_then(|value| value.checked_sub(acceleration))
        .ok_or(PhysicsError::ArithmeticOverflow {
            operation: "ballistic position",
        })?;
    checked_i64(result, "ballistic position").map(Millimeters::new)
}

fn sample_velocity(rng: &mut ChaCha8Rng, distribution: VelocityDistribution) -> i64 {
    match distribution {
        VelocityDistribution::Constant { value } => value.get(),
        VelocityDistribution::Uniform { min, max } => {
            let width = (i128::from(max.get()) - i128::from(min.get()) + 1) as u64;
            min.get() + sample_below(rng, width) as i64
        }
        VelocityDistribution::Normal { mean, sigma } => {
            sample_truncated_normal(rng, mean.get(), sigma.get())
        }
    }
}

fn sample_below(rng: &mut ChaCha8Rng, upper_exclusive: u64) -> u64 {
    debug_assert!(upper_exclusive > 0);
    let threshold = upper_exclusive.wrapping_neg() % upper_exclusive;
    loop {
        let value = rng.next_u64();
        if value >= threshold {
            return value % upper_exclusive;
        }
    }
}

fn sample_truncated_normal(rng: &mut ChaCha8Rng, mean: i64, sigma: i64) -> i64 {
    if sigma == 0 {
        return mean;
    }

    let limit = NORMAL_TRUNCATION_SIGMAS * NORMAL_SCALE;
    let centered = (0..64)
        .find_map(|_| {
            let sum: i128 = (0..12).map(|_| i128::from(rng.next_u32())).sum();
            let centered = sum - 6 * i128::from(u32::MAX);
            (centered.abs() <= limit).then_some(centered)
        })
        .unwrap_or(0);
    let offset = rounded_div(i128::from(sigma) * centered, NORMAL_SCALE);
    let sampled = (i128::from(mean) + offset).clamp(0, i128::from(i64::MAX));
    sampled as i64
}

fn radial_velocity(rng: &mut ChaCha8Rng, speed: i64) -> Result<Velocity3, PhysicsError> {
    let (x, y, z) = isotropic_direction_q30(rng);
    Ok(Velocity3 {
        x: MmPerSec::new(scale_q30(speed, x, "burst east velocity")?),
        y: MmPerSec::new(scale_q30(speed, y, "burst north velocity")?),
        z: MmPerSec::new(scale_q30(speed, z, "burst vertical velocity")?),
    })
}

fn isotropic_direction_q30(rng: &mut ChaCha8Rng) -> (i64, i64, i64) {
    loop {
        let x = (i64::from(rng.next_u32()) - (1_i64 << 31)) >> 1;
        let y = (i64::from(rng.next_u32()) - (1_i64 << 31)) >> 1;
        let radius_squared = i128::from(x) * i128::from(x) + i128::from(y) * i128::from(y);
        let unit_squared = i128::from(Q30_ONE) * i128::from(Q30_ONE);
        if radius_squared >= unit_squared {
            continue;
        }

        let root = integer_sqrt((unit_squared - radius_squared) as u128) as i64;
        let direction_x =
            rounded_div(2 * i128::from(x) * i128::from(root), i128::from(Q30_ONE)) as i64;
        let direction_y =
            rounded_div(2 * i128::from(y) * i128::from(root), i128::from(Q30_ONE)) as i64;
        let direction_z =
            i128::from(Q30_ONE) - rounded_div(2 * radius_squared, i128::from(Q30_ONE));
        return (direction_x, direction_y, direction_z as i64);
    }
}

fn add_velocity(left: Velocity3, right: Velocity3) -> Result<Velocity3, PhysicsError> {
    Ok(Velocity3 {
        x: MmPerSec::new(checked_add_i64(
            left.x.get(),
            right.x.get(),
            "particle east velocity",
        )?),
        y: MmPerSec::new(checked_add_i64(
            left.y.get(),
            right.y.get(),
            "particle north velocity",
        )?),
        z: MmPerSec::new(checked_add_i64(
            left.z.get(),
            right.z.get(),
            "particle vertical velocity",
        )?),
    })
}

fn checked_add_i64(left: i64, right: i64, operation: &'static str) -> Result<i64, PhysicsError> {
    left.checked_add(right)
        .ok_or(PhysicsError::ArithmeticOverflow { operation })
}

fn scale_q30(value: i64, factor: i64, operation: &'static str) -> Result<i64, PhysicsError> {
    let product = checked_mul(i128::from(value), i128::from(factor), operation)?;
    checked_i64(rounded_div(product, i128::from(Q30_ONE)), operation)
}

// CORDIC rotation in milli-degrees. Input precision is one milli-degree, so
// iterations below one milli-degree cannot add information.
fn sin_cos_q30(angle_mdeg: i32) -> (i64, i64) {
    const ATAN_MDEG: [i64; 17] = [
        45_000, 26_565, 14_036, 7_125, 3_576, 1_790, 895, 448, 224, 112, 56, 28, 14, 7, 3, 2, 1,
    ];
    const CORDIC_GAIN_INVERSE_Q30: i64 = 652_032_874;

    let mut angle = i64::from(angle_mdeg).rem_euclid(360_000);
    if angle >= 180_000 {
        angle -= 360_000;
    }
    let mut cosine_sign = 1_i64;
    if angle > 90_000 {
        angle = 180_000 - angle;
        cosine_sign = -1;
    } else if angle < -90_000 {
        angle = -180_000 - angle;
        cosine_sign = -1;
    }

    let mut x = CORDIC_GAIN_INVERSE_Q30;
    let mut y = 0_i64;
    let mut z = angle;
    for (shift, atan) in ATAN_MDEG.into_iter().enumerate() {
        let direction = if z >= 0 { 1 } else { -1 };
        let next_x = x - direction * (y >> shift);
        let next_y = y + direction * (x >> shift);
        z -= direction * atan;
        x = next_x;
        y = next_y;
    }
    (y, x * cosine_sign)
}

fn checked_mul(left: i128, right: i128, operation: &'static str) -> Result<i128, PhysicsError> {
    left.checked_mul(right)
        .ok_or(PhysicsError::ArithmeticOverflow { operation })
}

fn checked_i64(value: i128, operation: &'static str) -> Result<i64, PhysicsError> {
    i64::try_from(value).map_err(|_| PhysicsError::ArithmeticOverflow { operation })
}

fn rounded_div(numerator: i128, denominator: i128) -> i128 {
    debug_assert!(denominator > 0);
    let quotient = numerator / denominator;
    let remainder = numerator % denominator;
    let magnitude = remainder.abs();
    if magnitude >= denominator - magnitude {
        quotient + numerator.signum()
    } else {
        quotient
    }
}

fn integer_sqrt(mut value: u128) -> u128 {
    let mut result = 0_u128;
    let mut bit = 1_u128 << 126;
    while bit > value {
        bit >>= 2;
    }
    while bit != 0 {
        if value >= result + bit {
            value -= result + bit;
            result = (result >> 1) + bit;
        } else {
            result >>= 1;
        }
        bit >>= 2;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use pyrafx_core::Uuid;
    use pyrafx_model::{EffectFamily, Extensions};

    fn id(byte: u8) -> Id {
        Id::from_uuid(Uuid::from_bytes([byte; 16]))
    }

    fn cue(effect_id: Id, position_id: Id) -> Cue {
        Cue {
            id: id(1),
            track_id: id(2),
            effect_id,
            position_id,
            product_id: None,
            time: Micros::from_seconds(1),
            quantity: 1,
            tilt: MilliDegrees::ZERO,
            azimuth: MilliDegrees::ZERO,
            notes: None,
            extensions: Extensions::new(),
        }
    }

    fn position(position_id: Id) -> Position {
        Position {
            id: position_id,
            name: "origin".to_owned(),
            coordinates: Point3 {
                x: Millimeters::new(100),
                y: Millimeters::new(200),
                z: Millimeters::new(300),
            },
            reload_time: None,
            notes: None,
            extensions: Extensions::new(),
        }
    }

    fn effect(effect_id: Id, distribution: VelocityDistribution) -> EffectDef {
        EffectDef {
            id: effect_id,
            name: "shell".to_owned(),
            family: EffectFamily::Shell,
            seed: 42,
            components: vec![
                EffectComponent::Launch {
                    velocity: MmPerSec::new(10_000),
                    trail_particles: Some(12),
                },
                EffectComponent::Delay {
                    duration: Micros::from_seconds(2),
                },
                EffectComponent::Burst {
                    particle_count: 3,
                    velocity: distribution,
                    lifetime: Micros::from_seconds(3),
                    star_color: Some(Color { r: 1, g: 2, b: 3 }),
                },
            ],
            mass: None,
            extensions: Extensions::new(),
        }
    }

    #[test]
    fn vertical_launch_delay_and_burst_are_materialized() {
        let effect_id = id(3);
        let position_id = id(4);
        let simulation = simulate_cue(
            &cue(effect_id, position_id),
            &effect(
                effect_id,
                VelocityDistribution::Constant {
                    value: MmPerSec::new(5_000),
                },
            ),
            &position(position_id),
        )
        .unwrap();

        assert_eq!(simulation.model, MODEL_VERSION);
        assert_eq!(simulation.articles.len(), 1);
        assert_eq!(simulation.articles[0].events.len(), 2);
        let PhysicsEvent::Launch {
            state,
            trail_particles,
        } = &simulation.articles[0].events[0]
        else {
            panic!("expected launch")
        };
        assert_eq!(*trail_particles, Some(12));
        assert_eq!(state.velocity.x.get().abs(), 0);
        assert!(state.velocity.y.get().abs() <= 1);
        assert!((state.velocity.z.get() - 10_000).abs() <= 1);

        let PhysicsEvent::Burst { state, particles } = &simulation.articles[0].events[1] else {
            panic!("expected burst")
        };
        assert_eq!(state.at, Micros::from_seconds(3));
        assert_eq!(state.position.z, Millimeters::new(686));
        assert_eq!(state.velocity.z, MmPerSec::new(-9_614));
        assert_eq!(particles.len(), 3);
        assert_eq!(particles[0].lifetime, Micros::from_seconds(3));
        assert_eq!(particles[0].color, Some(Color { r: 1, g: 2, b: 3 }));
    }

    #[test]
    fn equal_inputs_are_exactly_reproducible() {
        let effect_id = id(3);
        let position_id = id(4);
        let cue = cue(effect_id, position_id);
        let effect = effect(
            effect_id,
            VelocityDistribution::Uniform {
                min: MmPerSec::new(4_000),
                max: MmPerSec::new(8_000),
            },
        );
        let position = position(position_id);
        let first = simulate_cue(&cue, &effect, &position).unwrap();
        let second = simulate_cue(&cue, &effect, &position).unwrap();
        assert_eq!(first, second);
        let PhysicsEvent::Burst { particles, .. } = &first.articles[0].events[1] else {
            panic!("expected burst")
        };
        assert_eq!(
            (
                particles[0].state.velocity.x.get(),
                particles[0].state.velocity.y.get(),
                particles[0].state.velocity.z.get(),
            ),
            // Golden ChaCha8/vector-sampling output for MODEL_VERSION.
            (6_420, -1_709, -7_012)
        );
        assert_eq!(
            serde_json::to_vec(&first).unwrap(),
            serde_json::to_vec(&second).unwrap()
        );
    }

    #[test]
    fn seed_and_article_stream_change_particles() {
        let effect_id = id(3);
        let position_id = id(4);
        let mut cue = cue(effect_id, position_id);
        cue.quantity = 2;
        let effect = effect(
            effect_id,
            VelocityDistribution::Constant {
                value: MmPerSec::new(5_000),
            },
        );
        let first = simulate_cue(&cue, &effect, &position(position_id)).unwrap();
        assert_ne!(first.articles[0].events, first.articles[1].events);

        let mut changed = effect.clone();
        changed.seed += 1;
        let second = simulate_cue(&cue, &changed, &position(position_id)).unwrap();
        assert_ne!(first.articles[0].events, second.articles[0].events);
    }

    #[test]
    fn limits_are_checked_before_allocation() {
        let effect_id = id(3);
        let position_id = id(4);
        let mut cue = cue(effect_id, position_id);
        cue.quantity = 2;
        let effect = effect(
            effect_id,
            VelocityDistribution::Constant {
                value: MmPerSec::new(1),
            },
        );
        let position = position(position_id);

        let article_error = simulate_cue_with_limits(
            &cue,
            &effect,
            &position,
            SimulationLimits {
                max_articles: 1,
                max_component_steps: 100,
                max_particles: 100,
            },
        )
        .unwrap_err();
        assert!(matches!(
            article_error,
            PhysicsError::LimitExceeded {
                resource: "article",
                ..
            }
        ));

        let particle_error = simulate_cue_with_limits(
            &cue,
            &effect,
            &position,
            SimulationLimits {
                max_articles: 2,
                max_component_steps: 100,
                max_particles: 5,
            },
        )
        .unwrap_err();
        assert!(matches!(
            particle_error,
            PhysicsError::LimitExceeded {
                resource: "particle",
                requested: 6,
                ..
            }
        ));

        let component_error = simulate_cue_with_limits(
            &cue,
            &effect,
            &position,
            SimulationLimits {
                max_articles: 2,
                max_component_steps: 5,
                max_particles: 100,
            },
        )
        .unwrap_err();
        assert!(matches!(
            component_error,
            PhysicsError::LimitExceeded {
                resource: "component step",
                requested: 6,
                ..
            }
        ));
    }

    #[test]
    fn zero_quantity_is_rejected() {
        let effect_id = id(3);
        let position_id = id(4);
        let mut cue = cue(effect_id, position_id);
        cue.quantity = 0;
        let error = simulate_cue(
            &cue,
            &effect(
                effect_id,
                VelocityDistribution::Constant {
                    value: MmPerSec::new(1),
                },
            ),
            &position(position_id),
        )
        .unwrap_err();
        assert!(matches!(
            error,
            PhysicsError::InvalidCue {
                parameter: "quantity",
                ..
            }
        ));
    }

    #[test]
    fn reference_mismatches_are_explicit() {
        let effect_id = id(3);
        let position_id = id(4);
        let cue = cue(effect_id, position_id);
        let distribution = VelocityDistribution::Constant {
            value: MmPerSec::new(1),
        };
        let error =
            simulate_cue(&cue, &effect(id(5), distribution), &position(position_id)).unwrap_err();
        assert!(matches!(
            error,
            PhysicsError::ReferenceMismatch { kind: "effect", .. }
        ));

        let error =
            simulate_cue(&cue, &effect(effect_id, distribution), &position(id(5))).unwrap_err();
        assert!(matches!(
            error,
            PhysicsError::ReferenceMismatch {
                kind: "position",
                ..
            }
        ));
    }

    #[test]
    fn invalid_velocity_parameters_are_rejected() {
        let effect_id = id(3);
        let position_id = id(4);
        let cue = cue(effect_id, position_id);
        let position = position(position_id);
        let invalid = [
            VelocityDistribution::Constant {
                value: MmPerSec::new(-1),
            },
            VelocityDistribution::Uniform {
                min: MmPerSec::new(5),
                max: MmPerSec::new(4),
            },
            VelocityDistribution::Normal {
                mean: MmPerSec::new(1),
                sigma: MmPerSec::new(-1),
            },
        ];
        for distribution in invalid {
            assert!(matches!(
                simulate_cue(&cue, &effect(effect_id, distribution), &position),
                Err(PhysicsError::InvalidParameter { .. })
            ));
        }

        let mut invalid_launch = effect(
            effect_id,
            VelocityDistribution::Constant {
                value: MmPerSec::new(1),
            },
        );
        invalid_launch.components[0] = EffectComponent::Launch {
            velocity: MmPerSec::new(-1),
            trail_particles: None,
        };
        assert!(matches!(
            simulate_cue(&cue, &invalid_launch, &position),
            Err(PhysicsError::InvalidParameter { .. })
        ));
    }

    #[test]
    fn propagation_applies_integer_gravity_and_checks_time() {
        let state = BallisticState {
            at: Micros::ZERO,
            position: Point3 {
                x: Millimeters::ZERO,
                y: Millimeters::ZERO,
                z: Millimeters::ZERO,
            },
            velocity: Velocity3 {
                x: MmPerSec::new(1_000),
                y: MmPerSec::new(-2_000),
                z: MmPerSec::new(10_000),
            },
        };
        let after = propagate(state, Micros::from_seconds(1)).unwrap();
        assert_eq!(after.position.x, Millimeters::new(1_000));
        assert_eq!(after.position.y, Millimeters::new(-2_000));
        assert_eq!(after.position.z, Millimeters::new(5_096));
        assert_eq!(after.velocity.z, MmPerSec::new(193));

        let overflowing = BallisticState {
            at: Micros::new(u64::MAX),
            ..state
        };
        assert!(matches!(
            propagate(overflowing, Micros::new(1)),
            Err(PhysicsError::ArithmeticOverflow {
                operation: "ballistic time"
            })
        ));
    }

    #[test]
    fn orientation_follows_azimuth_convention() {
        let east = oriented_velocity(
            MmPerSec::new(10_000),
            MilliDegrees::from_degrees(90),
            MilliDegrees::from_degrees(90),
        )
        .unwrap();
        assert!((east.x.get() - 10_000).abs() <= 2);
        assert!(east.y.get().abs() <= 2);
        assert!(east.z.get().abs() <= 2);

        let north = oriented_velocity(
            MmPerSec::new(10_000),
            MilliDegrees::from_degrees(90),
            MilliDegrees::ZERO,
        )
        .unwrap();
        assert!(north.x.get().abs() <= 2);
        assert!((north.y.get() - 10_000).abs() <= 2);
    }

    #[test]
    fn delay_before_launch_does_not_make_an_idle_article_fall() {
        let effect_id = id(3);
        let position_id = id(4);
        let mut effect = effect(
            effect_id,
            VelocityDistribution::Constant {
                value: MmPerSec::new(0),
            },
        );
        effect.components = vec![
            EffectComponent::Delay {
                duration: Micros::from_seconds(2),
            },
            EffectComponent::Burst {
                particle_count: 0,
                velocity: VelocityDistribution::Constant {
                    value: MmPerSec::new(0),
                },
                lifetime: Micros::ZERO,
                star_color: None,
            },
        ];
        let simulation = simulate_cue(
            &cue(effect_id, position_id),
            &effect,
            &position(position_id),
        )
        .unwrap();
        let PhysicsEvent::Burst { state, particles } = &simulation.articles[0].events[0] else {
            panic!("expected burst")
        };
        assert_eq!(state.at, Micros::from_seconds(3));
        assert_eq!(state.position, position(position_id).coordinates);
        assert!(particles.is_empty());
    }

    #[test]
    fn uniform_and_normal_draws_stay_in_their_documented_ranges() {
        let mut rng = ChaCha8Rng::seed_from_u64(7);
        let uniform = VelocityDistribution::Uniform {
            min: MmPerSec::new(10),
            max: MmPerSec::new(20),
        };
        for _ in 0..1_000 {
            assert!((10..=20).contains(&sample_velocity(&mut rng, uniform)));
        }

        let normal = VelocityDistribution::Normal {
            mean: MmPerSec::new(10_000),
            sigma: MmPerSec::new(1_000),
        };
        for _ in 0..1_000 {
            assert!((7_000..=13_000).contains(&sample_velocity(&mut rng, normal)));
        }
        assert_eq!(sample_truncated_normal(&mut rng, 123, 0), 123);
    }

    #[test]
    fn helper_rounding_and_square_root_are_stable() {
        assert_eq!(rounded_div(15, 10), 2);
        assert_eq!(rounded_div(14, 10), 1);
        assert_eq!(rounded_div(-15, 10), -2);
        assert_eq!(rounded_div(-14, 10), -1);
        assert_eq!(integer_sqrt(0), 0);
        assert_eq!(integer_sqrt(1), 1);
        assert_eq!(integer_sqrt(15), 3);
        assert_eq!(integer_sqrt(16), 4);
        assert_eq!(integer_sqrt(u128::MAX), u64::MAX.into());
    }

    #[test]
    fn output_serialization_carries_model_provenance() {
        let effect_id = id(3);
        let position_id = id(4);
        let simulation = simulate_cue(
            &cue(effect_id, position_id),
            &effect(
                effect_id,
                VelocityDistribution::Constant {
                    value: MmPerSec::new(1),
                },
            ),
            &position(position_id),
        )
        .unwrap();
        let json = serde_json::to_value(simulation).unwrap();
        assert_eq!(json["model"], MODEL_VERSION);
        assert_eq!(json["articles"][0]["events"][0]["type"], "launch");
        assert_eq!(json["articles"][0]["events"][1]["type"], "burst");
    }

    #[test]
    fn committed_demo_shell_simulates_with_normal_distribution() {
        let document = pyrafx_model::PyraFile::parse(include_str!("../../../examples/demo.pyra"))
            .expect("committed demo parses");
        let cue = &document.cues[0];
        let effect = document
            .effects
            .iter()
            .find(|effect| effect.id == cue.effect_id)
            .unwrap();
        let position = document
            .positions
            .iter()
            .find(|position| position.id == cue.position_id)
            .unwrap();
        let simulation = simulate_cue(cue, effect, position).unwrap();
        let PhysicsEvent::Burst { state, particles } = &simulation.articles[0].events[1] else {
            panic!("expected burst")
        };
        assert_eq!(state.at, Micros::new(7_400_000));
        assert_eq!(particles.len(), 240);
    }
}
