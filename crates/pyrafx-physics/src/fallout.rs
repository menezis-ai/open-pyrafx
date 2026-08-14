//! Wind, quadratic drag and buffered fallout envelopes.

use pyrafx_core::{Id, Micros, Millimeters, MmPerSec};
use pyrafx_model::Point3;
use serde::Serialize;
use thiserror::Error;

use super::{
    BallisticState, CueSimulation, GRAVITY_MM_PER_SEC2, PhysicsEvent, Velocity3, integer_sqrt,
    rounded_div,
};

/// Stable identifier of the M3-B fallout rules and integration behavior.
pub const FALLOUT_RULESET_VERSION: &str = "pyrafx-fallout-v1";

/// Mandatory warning embedded in every fallout report.
pub const FALLOUT_DISCLAIMER: &str = "Decision-support preview only; not a regulatory safety distance, certification, or firing instruction.";

const FIXED_SCALE: i128 = 1_000_000;
const DEFAULT_STEP: Micros = Micros::from_millis(20);
const DEFAULT_MAX_FLIGHT: Micros = Micros::from_seconds(120);
const DEFAULT_MAX_TOTAL_STEPS: u64 = 10_000_000;
const DEFAULT_MAX_IMPACTS: u64 = 1_000_000;

/// Horizontal wind velocity in the show site frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct WindVelocity {
    /// Eastward component, positive east.
    pub east: MmPerSec,
    /// Northward component, positive north.
    pub north: MmPerSec,
}

impl WindVelocity {
    /// No horizontal wind.
    pub const CALM: Self = Self {
        east: MmPerSec::ZERO,
        north: MmPerSec::ZERO,
    };
}

/// One altitude sample in a vertical wind profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct WindLayer {
    /// Absolute altitude in the show site frame.
    pub altitude: Millimeters,
    /// Horizontal wind at this altitude.
    pub velocity: WindVelocity,
}

/// Validated, linearly interpolated vertical wind profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WindProfile {
    layers: Vec<WindLayer>,
}

impl WindProfile {
    /// Builds a profile whose layers are strictly ordered by altitude.
    ///
    /// Values below the first layer or above the last layer are clamped to
    /// the nearest declared velocity. Values between layers are interpolated
    /// with checked integer arithmetic.
    pub fn new(layers: Vec<WindLayer>) -> Result<Self, FalloutError> {
        if layers.is_empty() {
            return Err(FalloutError::InvalidWindProfile {
                reason: "at least one layer is required",
            });
        }
        if layers
            .windows(2)
            .any(|pair| pair[0].altitude >= pair[1].altitude)
        {
            return Err(FalloutError::InvalidWindProfile {
                reason: "layer altitudes must be strictly increasing",
            });
        }
        Ok(Self { layers })
    }

    /// A profile with zero wind at every altitude.
    pub fn calm() -> Self {
        Self {
            layers: vec![WindLayer {
                altitude: Millimeters::ZERO,
                velocity: WindVelocity::CALM,
            }],
        }
    }

    /// Returns the declared layers in interpolation order.
    pub fn layers(&self) -> &[WindLayer] {
        &self.layers
    }

    /// Resolves horizontal wind at one absolute altitude.
    pub fn velocity_at(&self, altitude: Millimeters) -> Result<WindVelocity, FalloutError> {
        let first = self.layers[0];
        if altitude <= first.altitude {
            return Ok(first.velocity);
        }
        let last = self.layers[self.layers.len() - 1];
        if altitude >= last.altitude {
            return Ok(last.velocity);
        }

        let upper_index = self
            .layers
            .partition_point(|layer| layer.altitude < altitude);
        let lower = self.layers[upper_index - 1];
        let upper = self.layers[upper_index];
        Ok(WindVelocity {
            east: interpolate_velocity(lower, upper, altitude, |wind| wind.east)?,
            north: interpolate_velocity(lower, upper, altitude, |wind| wind.north)?,
        })
    }
}

/// Aerodynamic approximation applied to a particle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DragModel {
    /// Vacuum-like trajectory. Wind has no effect without aerodynamic drag.
    None,
    /// Quadratic drag expressed through still-air terminal velocity.
    Quadratic {
        /// Positive terminal speed in mm/s.
        terminal_velocity: MmPerSec,
    },
}

/// Numerical and policy inputs for one fallout report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct FalloutConfig {
    /// Fixed maximum integration step.
    pub integration_step: Micros,
    /// Maximum simulated duration for each particle.
    pub max_flight_time: Micros,
    /// Maximum integration steps shared by the entire report.
    pub max_total_steps: u64,
    /// Maximum particle impacts materialized by the report.
    pub max_impacts: u64,
    /// Absolute ground plane altitude in the site frame.
    pub ground_altitude: Millimeters,
    /// Non-negative horizontal buffer added to each observed impact bound.
    pub horizontal_margin: Millimeters,
}

impl FalloutConfig {
    /// Creates a configuration with explicit ground and margin policy.
    ///
    /// The technical defaults are a 20 ms integration step, a 120 s maximum
    /// flight, ten million total integration steps and one million impacts.
    /// Callers remain responsible for choosing and documenting the horizontal
    /// margin.
    pub const fn new(ground_altitude: Millimeters, horizontal_margin: Millimeters) -> Self {
        Self {
            integration_step: DEFAULT_STEP,
            max_flight_time: DEFAULT_MAX_FLIGHT,
            max_total_steps: DEFAULT_MAX_TOTAL_STEPS,
            max_impacts: DEFAULT_MAX_IMPACTS,
            ground_altitude,
            horizontal_margin,
        }
    }
}

/// One simulated ground impact.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Impact {
    /// Particle index within the burst.
    pub particle_index: u32,
    /// Absolute show time of the ground-plane crossing.
    pub at: Micros,
    /// Ground impact position. `z` equals the configured ground altitude.
    pub position: Point3,
    /// Interpolated velocity at impact.
    pub velocity: Velocity3,
    /// Duration from burst to impact.
    pub flight_time: Micros,
    /// Fixed integration steps consumed by this particle.
    pub integration_steps: u64,
}

/// Axis-aligned horizontal bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Bounds2 {
    /// Western bound.
    pub min_x: Millimeters,
    /// Eastern bound.
    pub max_x: Millimeters,
    /// Southern bound.
    pub min_y: Millimeters,
    /// Northern bound.
    pub max_y: Millimeters,
}

/// Observed impact bounds and their explicit horizontal buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct BufferedEnvelope {
    /// Tight axis-aligned bounds of the simulated impacts.
    pub observed: Bounds2,
    /// Bounds expanded in every horizontal direction by `margin`.
    pub buffered: Bounds2,
    /// Caller-supplied buffer; no implicit regulatory value is assumed.
    pub margin: Millimeters,
}

/// Fallout result for one burst event in one article.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BurstFallout {
    /// Article index from the ballistic simulation.
    pub article_index: u32,
    /// Event index within that article.
    pub event_index: usize,
    /// Absolute burst time.
    pub burst_at: Micros,
    /// Particle impacts in stable source order.
    pub impacts: Vec<Impact>,
    /// Absent for a burst with zero particles.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub envelope: Option<BufferedEnvelope>,
}

/// Auditable M3-B fallout analysis for one cue simulation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FalloutReport {
    /// Fallout ruleset identifier.
    pub ruleset: &'static str,
    /// Ballistic event model consumed by the report.
    pub ballistic_model: &'static str,
    /// Mandatory safety-boundary warning.
    pub disclaimer: &'static str,
    /// Cue being analyzed.
    pub cue_id: Id,
    /// Complete wind profile used by the analysis.
    pub wind: WindProfile,
    /// Drag approximation used by every particle.
    pub drag: DragModel,
    /// Integration and buffer policy.
    pub config: FalloutConfig,
    /// Burst reports in article and event order.
    pub bursts: Vec<BurstFallout>,
    /// Total integration work consumed by the report.
    pub total_integration_steps: u64,
}

impl FalloutReport {
    /// Counts materialized impacts across every burst with checked arithmetic.
    pub fn impact_count(&self) -> Result<u64, FalloutError> {
        self.bursts.iter().try_fold(0_u64, |total, burst| {
            let count = u64::try_from(burst.impacts.len()).map_err(|_| {
                FalloutError::ArithmeticOverflow {
                    operation: "fallout impact count",
                }
            })?;
            total
                .checked_add(count)
                .ok_or(FalloutError::ArithmeticOverflow {
                    operation: "fallout impact count",
                })
        })
    }
}

/// M3-B validation and integration failures.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum FalloutError {
    /// A wind profile cannot be interpolated deterministically.
    #[error("invalid wind profile: {reason}")]
    InvalidWindProfile {
        /// Human-readable reason.
        reason: &'static str,
    },
    /// A drag parameter is outside the supported domain.
    #[error("invalid drag model: {reason}")]
    InvalidDragModel {
        /// Human-readable reason.
        reason: &'static str,
    },
    /// Integration or margin configuration is invalid.
    #[error("invalid fallout configuration: {reason}")]
    InvalidConfig {
        /// Human-readable reason.
        reason: &'static str,
    },
    /// A particle begins below the configured ground plane.
    #[error(
        "article {article_index} event {event_index} particle {particle_index} starts below ground"
    )]
    InitialStateBelowGround {
        /// Article index.
        article_index: u32,
        /// Event index.
        event_index: usize,
        /// Particle index.
        particle_index: u32,
    },
    /// A particle did not reach the ground within the configured duration.
    #[error(
        "article {article_index} event {event_index} particle {particle_index} did not reach ground within {max_flight_time}"
    )]
    NoGroundImpact {
        /// Article index.
        article_index: u32,
        /// Event index.
        event_index: usize,
        /// Particle index.
        particle_index: u32,
        /// Configured duration limit.
        max_flight_time: Micros,
    },
    /// The shared integration-work limit was exhausted.
    #[error("fallout integration step limit exceeded: limit {limit}")]
    StepLimitExceeded {
        /// Configured total step maximum.
        limit: u64,
    },
    /// A report would materialize more impacts than its configured limit.
    #[error("fallout impact limit exceeded: requested {requested}, limit {limit}")]
    ImpactLimitExceeded {
        /// Particle impacts requested by all bursts.
        requested: u64,
        /// Configured maximum.
        limit: u64,
    },
    /// Checked integer arithmetic rejected an unrepresentable result.
    #[error("integer overflow in {operation}")]
    ArithmeticOverflow {
        /// Calculation that overflowed.
        operation: &'static str,
    },
}

/// Propagates one state through wind and drag for a fixed duration.
///
/// This is the renderer-facing trajectory primitive. It does not stop at the
/// ground plane; [`analyze_fallout`] adds ground crossing and report policy.
pub fn propagate_in_atmosphere(
    state: BallisticState,
    elapsed: Micros,
    wind: &WindProfile,
    drag: DragModel,
    integration_step: Micros,
) -> Result<BallisticState, FalloutError> {
    validate_drag(drag)?;
    if integration_step == Micros::ZERO {
        return Err(FalloutError::InvalidConfig {
            reason: "integration_step must be positive",
        });
    }
    let step_count = elapsed
        .get()
        .checked_add(integration_step.get() - 1)
        .map(|value| value / integration_step.get())
        .ok_or(FalloutError::ArithmeticOverflow {
            operation: "atmospheric propagation step count",
        })?;
    if step_count > DEFAULT_MAX_TOTAL_STEPS {
        return Err(FalloutError::StepLimitExceeded {
            limit: DEFAULT_MAX_TOTAL_STEPS,
        });
    }

    let mut fixed = FixedState::from_state(state)?;
    let mut remaining = elapsed.get();
    while remaining > 0 {
        let step = remaining.min(integration_step.get());
        fixed = advance_fixed(fixed, Micros::new(step), wind, drag)?;
        remaining -= step;
    }
    fixed.to_state()
}

/// Computes ground impacts and buffered horizontal envelopes for every burst.
pub fn analyze_fallout(
    simulation: &CueSimulation,
    wind: &WindProfile,
    drag: DragModel,
    config: FalloutConfig,
) -> Result<FalloutReport, FalloutError> {
    validate_fallout_inputs(drag, config)?;
    let impact_count =
        simulation
            .burst_particle_count()
            .map_err(|_| FalloutError::ArithmeticOverflow {
                operation: "fallout impact count",
            })?;
    if impact_count > config.max_impacts {
        return Err(FalloutError::ImpactLimitExceeded {
            requested: impact_count,
            limit: config.max_impacts,
        });
    }

    let mut total_steps = 0_u64;
    let mut bursts = Vec::new();
    for article in &simulation.articles {
        for (event_index, event) in article.events.iter().enumerate() {
            let PhysicsEvent::Burst { state, particles } = event else {
                continue;
            };
            let mut impacts = Vec::with_capacity(particles.len());
            for particle in particles {
                impacts.push(integrate_to_ground(
                    particle.index,
                    particle.state,
                    article.article_index,
                    event_index,
                    wind,
                    drag,
                    config,
                    &mut total_steps,
                )?);
            }
            let envelope = envelope(&impacts, config.horizontal_margin)?;
            bursts.push(BurstFallout {
                article_index: article.article_index,
                event_index,
                burst_at: state.at,
                impacts,
                envelope,
            });
        }
    }

    Ok(FalloutReport {
        ruleset: FALLOUT_RULESET_VERSION,
        ballistic_model: simulation.model,
        disclaimer: FALLOUT_DISCLAIMER,
        cue_id: simulation.cue_id,
        wind: wind.clone(),
        drag,
        config,
        bursts,
        total_integration_steps: total_steps,
    })
}

/// Validates drag and integration policy without running a simulation.
///
/// Show-wide planners should call this even when a document contains no cue,
/// so invalid assumptions cannot hide behind an empty workload.
pub fn validate_fallout_inputs(drag: DragModel, config: FalloutConfig) -> Result<(), FalloutError> {
    validate_drag(drag)?;
    validate_config(config)
}

fn validate_drag(drag: DragModel) -> Result<(), FalloutError> {
    if let DragModel::Quadratic { terminal_velocity } = drag
        && terminal_velocity.get() <= 0
    {
        return Err(FalloutError::InvalidDragModel {
            reason: "terminal_velocity must be positive",
        });
    }
    Ok(())
}

fn validate_config(config: FalloutConfig) -> Result<(), FalloutError> {
    if config.integration_step == Micros::ZERO {
        return Err(FalloutError::InvalidConfig {
            reason: "integration_step must be positive",
        });
    }
    if config.max_flight_time == Micros::ZERO {
        return Err(FalloutError::InvalidConfig {
            reason: "max_flight_time must be positive",
        });
    }
    if config.max_total_steps == 0 {
        return Err(FalloutError::InvalidConfig {
            reason: "max_total_steps must be positive",
        });
    }
    if config.max_impacts == 0 {
        return Err(FalloutError::InvalidConfig {
            reason: "max_impacts must be positive",
        });
    }
    if config.horizontal_margin.get() < 0 {
        return Err(FalloutError::InvalidConfig {
            reason: "horizontal_margin must be non-negative",
        });
    }
    Ok(())
}

fn interpolate_velocity(
    lower: WindLayer,
    upper: WindLayer,
    altitude: Millimeters,
    component: impl Fn(WindVelocity) -> MmPerSec,
) -> Result<MmPerSec, FalloutError> {
    let offset = i128::from(altitude.get()) - i128::from(lower.altitude.get());
    let span = i128::from(upper.altitude.get()) - i128::from(lower.altitude.get());
    let lower_value = i128::from(component(lower.velocity).get());
    let delta = i128::from(component(upper.velocity).get()) - lower_value;
    let interpolated = checked_add(
        lower_value,
        rounded_div(checked_mul(delta, offset, "wind interpolation")?, span),
        "wind interpolation",
    )?;
    Ok(MmPerSec::new(checked_i64(
        interpolated,
        "wind interpolation",
    )?))
}

#[derive(Debug, Clone, Copy)]
struct FixedState {
    at: Micros,
    position: [i128; 3],
    velocity: [i128; 3],
}

impl FixedState {
    fn from_state(state: BallisticState) -> Result<Self, FalloutError> {
        Ok(Self {
            at: state.at,
            position: [
                scale(state.position.x.get(), "fixed east position")?,
                scale(state.position.y.get(), "fixed north position")?,
                scale(state.position.z.get(), "fixed vertical position")?,
            ],
            velocity: [
                scale(state.velocity.x.get(), "fixed east velocity")?,
                scale(state.velocity.y.get(), "fixed north velocity")?,
                scale(state.velocity.z.get(), "fixed vertical velocity")?,
            ],
        })
    }

    fn to_state(self) -> Result<BallisticState, FalloutError> {
        Ok(BallisticState {
            at: self.at,
            position: Point3 {
                x: Millimeters::new(unscale(self.position[0], "east position")?),
                y: Millimeters::new(unscale(self.position[1], "north position")?),
                z: Millimeters::new(unscale(self.position[2], "vertical position")?),
            },
            velocity: Velocity3 {
                x: MmPerSec::new(unscale(self.velocity[0], "east velocity")?),
                y: MmPerSec::new(unscale(self.velocity[1], "north velocity")?),
                z: MmPerSec::new(unscale(self.velocity[2], "vertical velocity")?),
            },
        })
    }
}

fn advance_fixed(
    current: FixedState,
    elapsed: Micros,
    wind: &WindProfile,
    drag: DragModel,
) -> Result<FixedState, FalloutError> {
    let public = current.to_state()?;
    let acceleration = acceleration(public, wind, drag)?;
    let elapsed_us = i128::from(elapsed.get());

    let mut next = current;
    next.at = next
        .at
        .get()
        .checked_add(elapsed.get())
        .map(Micros::new)
        .ok_or(FalloutError::ArithmeticOverflow {
            operation: "atmospheric propagation time",
        })?;

    for (axis, acceleration) in acceleration.into_iter().enumerate() {
        let velocity_delta =
            checked_mul(i128::from(acceleration), elapsed_us, "atmospheric velocity")?;
        next.velocity[axis] = checked_add(
            current.velocity[axis],
            velocity_delta,
            "atmospheric velocity",
        )?;
        let velocity_sum = checked_add(
            current.velocity[axis],
            next.velocity[axis],
            "atmospheric displacement",
        )?;
        let displacement = rounded_div(
            checked_mul(velocity_sum, elapsed_us, "atmospheric displacement")?,
            2 * FIXED_SCALE,
        );
        next.position[axis] =
            checked_add(current.position[axis], displacement, "atmospheric position")?;
    }
    Ok(next)
}

fn acceleration(
    state: BallisticState,
    wind: &WindProfile,
    drag: DragModel,
) -> Result<[i64; 3], FalloutError> {
    let DragModel::Quadratic { terminal_velocity } = drag else {
        return Ok([0, 0, -GRAVITY_MM_PER_SEC2]);
    };
    let air = wind.velocity_at(state.position.z)?;
    let relative = [
        checked_sub_i64(
            state.velocity.x.get(),
            air.east.get(),
            "relative east velocity",
        )?,
        checked_sub_i64(
            state.velocity.y.get(),
            air.north.get(),
            "relative north velocity",
        )?,
        state.velocity.z.get(),
    ];
    let speed_squared = relative.iter().try_fold(0_i128, |sum, value| {
        checked_add(
            sum,
            checked_mul(
                i128::from(*value),
                i128::from(*value),
                "relative speed squared",
            )?,
            "relative speed squared",
        )
    })?;
    let speed = integer_sqrt(speed_squared as u128) as i128;
    let terminal_squared = checked_mul(
        i128::from(terminal_velocity.get()),
        i128::from(terminal_velocity.get()),
        "terminal velocity squared",
    )?;

    let mut result = [0_i64; 3];
    for axis in 0..3 {
        let numerator = checked_mul(
            checked_mul(
                -i128::from(GRAVITY_MM_PER_SEC2),
                speed,
                "quadratic drag acceleration",
            )?,
            i128::from(relative[axis]),
            "quadratic drag acceleration",
        )?;
        result[axis] = checked_i64(
            rounded_div(numerator, terminal_squared),
            "quadratic drag acceleration",
        )?;
    }
    result[2] =
        result[2]
            .checked_sub(GRAVITY_MM_PER_SEC2)
            .ok_or(FalloutError::ArithmeticOverflow {
                operation: "vertical acceleration",
            })?;
    Ok(result)
}

#[allow(clippy::too_many_arguments)]
fn integrate_to_ground(
    particle_index: u32,
    initial: BallisticState,
    article_index: u32,
    event_index: usize,
    wind: &WindProfile,
    drag: DragModel,
    config: FalloutConfig,
    total_steps: &mut u64,
) -> Result<Impact, FalloutError> {
    if initial.position.z < config.ground_altitude {
        return Err(FalloutError::InitialStateBelowGround {
            article_index,
            event_index,
            particle_index,
        });
    }
    if initial.position.z == config.ground_altitude && initial.velocity.z.get() <= 0 {
        return Ok(Impact {
            particle_index,
            at: initial.at,
            position: initial.position,
            velocity: initial.velocity,
            flight_time: Micros::ZERO,
            integration_steps: 0,
        });
    }

    let ground_fixed = scale(config.ground_altitude.get(), "ground altitude")?;
    let mut current = FixedState::from_state(initial)?;
    let mut elapsed = 0_u64;
    let mut particle_steps = 0_u64;
    while elapsed < config.max_flight_time.get() {
        if *total_steps >= config.max_total_steps {
            return Err(FalloutError::StepLimitExceeded {
                limit: config.max_total_steps,
            });
        }
        let step_us = config
            .integration_step
            .get()
            .min(config.max_flight_time.get() - elapsed);
        let next = advance_fixed(current, Micros::new(step_us), wind, drag)?;
        *total_steps += 1;
        particle_steps += 1;

        if current.position[2] >= ground_fixed && next.position[2] <= ground_fixed {
            return interpolate_impact(
                particle_index,
                initial.at,
                current,
                next,
                ground_fixed,
                config.ground_altitude,
                particle_steps,
            );
        }
        current = next;
        elapsed += step_us;
    }

    Err(FalloutError::NoGroundImpact {
        article_index,
        event_index,
        particle_index,
        max_flight_time: config.max_flight_time,
    })
}

fn interpolate_impact(
    particle_index: u32,
    initial_at: Micros,
    lower: FixedState,
    upper: FixedState,
    ground_fixed: i128,
    ground_altitude: Millimeters,
    integration_steps: u64,
) -> Result<Impact, FalloutError> {
    let numerator = lower.position[2] - ground_fixed;
    let denominator = lower.position[2] - upper.position[2];
    let step_us = upper.at.get() - lower.at.get();
    let crossing_us = checked_i64(
        rounded_div(
            checked_mul(i128::from(step_us), numerator, "ground crossing time")?,
            denominator,
        ),
        "ground crossing time",
    )? as u64;
    let at = lower
        .at
        .get()
        .checked_add(crossing_us)
        .map(Micros::new)
        .ok_or(FalloutError::ArithmeticOverflow {
            operation: "ground impact time",
        })?;

    let x = interpolate_fixed(
        lower.position[0],
        upper.position[0],
        numerator,
        denominator,
        "impact east position",
    )?;
    let y = interpolate_fixed(
        lower.position[1],
        upper.position[1],
        numerator,
        denominator,
        "impact north position",
    )?;
    let vx = interpolate_fixed(
        lower.velocity[0],
        upper.velocity[0],
        numerator,
        denominator,
        "impact east velocity",
    )?;
    let vy = interpolate_fixed(
        lower.velocity[1],
        upper.velocity[1],
        numerator,
        denominator,
        "impact north velocity",
    )?;
    let vz = interpolate_fixed(
        lower.velocity[2],
        upper.velocity[2],
        numerator,
        denominator,
        "impact vertical velocity",
    )?;
    let flight_time = at
        .checked_sub(initial_at)
        .map_err(|_| FalloutError::ArithmeticOverflow {
            operation: "impact flight time",
        })?;

    Ok(Impact {
        particle_index,
        at,
        position: Point3 {
            x: Millimeters::new(unscale(x, "impact east position")?),
            y: Millimeters::new(unscale(y, "impact north position")?),
            z: ground_altitude,
        },
        velocity: Velocity3 {
            x: MmPerSec::new(unscale(vx, "impact east velocity")?),
            y: MmPerSec::new(unscale(vy, "impact north velocity")?),
            z: MmPerSec::new(unscale(vz, "impact vertical velocity")?),
        },
        flight_time,
        integration_steps,
    })
}

fn interpolate_fixed(
    lower: i128,
    upper: i128,
    numerator: i128,
    denominator: i128,
    operation: &'static str,
) -> Result<i128, FalloutError> {
    checked_add(
        lower,
        rounded_div(
            checked_mul(upper - lower, numerator, operation)?,
            denominator,
        ),
        operation,
    )
}

fn envelope(
    impacts: &[Impact],
    margin: Millimeters,
) -> Result<Option<BufferedEnvelope>, FalloutError> {
    let Some(first) = impacts.first() else {
        return Ok(None);
    };
    let mut observed = Bounds2 {
        min_x: first.position.x,
        max_x: first.position.x,
        min_y: first.position.y,
        max_y: first.position.y,
    };
    for impact in &impacts[1..] {
        observed.min_x = observed.min_x.min(impact.position.x);
        observed.max_x = observed.max_x.max(impact.position.x);
        observed.min_y = observed.min_y.min(impact.position.y);
        observed.max_y = observed.max_y.max(impact.position.y);
    }
    let buffered = Bounds2 {
        min_x: checked_distance_sub(observed.min_x, margin, "buffered west bound")?,
        max_x: checked_distance_add(observed.max_x, margin, "buffered east bound")?,
        min_y: checked_distance_sub(observed.min_y, margin, "buffered south bound")?,
        max_y: checked_distance_add(observed.max_y, margin, "buffered north bound")?,
    };
    Ok(Some(BufferedEnvelope {
        observed,
        buffered,
        margin,
    }))
}

fn checked_distance_add(
    left: Millimeters,
    right: Millimeters,
    operation: &'static str,
) -> Result<Millimeters, FalloutError> {
    left.get()
        .checked_add(right.get())
        .map(Millimeters::new)
        .ok_or(FalloutError::ArithmeticOverflow { operation })
}

fn checked_distance_sub(
    left: Millimeters,
    right: Millimeters,
    operation: &'static str,
) -> Result<Millimeters, FalloutError> {
    left.get()
        .checked_sub(right.get())
        .map(Millimeters::new)
        .ok_or(FalloutError::ArithmeticOverflow { operation })
}

fn scale(value: i64, operation: &'static str) -> Result<i128, FalloutError> {
    checked_mul(i128::from(value), FIXED_SCALE, operation)
}

fn unscale(value: i128, operation: &'static str) -> Result<i64, FalloutError> {
    checked_i64(rounded_div(value, FIXED_SCALE), operation)
}

fn checked_mul(left: i128, right: i128, operation: &'static str) -> Result<i128, FalloutError> {
    left.checked_mul(right)
        .ok_or(FalloutError::ArithmeticOverflow { operation })
}

fn checked_add(left: i128, right: i128, operation: &'static str) -> Result<i128, FalloutError> {
    left.checked_add(right)
        .ok_or(FalloutError::ArithmeticOverflow { operation })
}

fn checked_i64(value: i128, operation: &'static str) -> Result<i64, FalloutError> {
    i64::try_from(value).map_err(|_| FalloutError::ArithmeticOverflow { operation })
}

fn checked_sub_i64(left: i64, right: i64, operation: &'static str) -> Result<i64, FalloutError> {
    left.checked_sub(right)
        .ok_or(FalloutError::ArithmeticOverflow { operation })
}

#[cfg(test)]
mod tests {
    use super::*;
    use pyrafx_core::Uuid;
    use pyrafx_model::Color;

    use crate::{ArticleSimulation, Particle};

    fn id(byte: u8) -> Id {
        Id::from_uuid(Uuid::from_bytes([byte; 16]))
    }

    fn state(z: i64, velocity: Velocity3) -> BallisticState {
        BallisticState {
            at: Micros::from_seconds(2),
            position: Point3 {
                x: Millimeters::new(1_000),
                y: Millimeters::new(2_000),
                z: Millimeters::new(z),
            },
            velocity,
        }
    }

    fn simulation(states: &[BallisticState]) -> CueSimulation {
        let burst_state = states.first().copied().unwrap_or_else(|| {
            state(
                1_000,
                Velocity3 {
                    x: MmPerSec::ZERO,
                    y: MmPerSec::ZERO,
                    z: MmPerSec::ZERO,
                },
            )
        });
        let particles = states
            .iter()
            .enumerate()
            .map(|(index, state)| Particle {
                index: index as u32,
                state: *state,
                lifetime: Micros::from_seconds(1),
                color: Some(Color { r: 1, g: 2, b: 3 }),
            })
            .collect();
        CueSimulation {
            model: crate::MODEL_VERSION,
            cue_id: id(1),
            effect_id: id(2),
            seed: 42,
            articles: vec![ArticleSimulation {
                article_index: 0,
                events: vec![PhysicsEvent::Burst {
                    state: burst_state,
                    particles,
                }],
            }],
        }
    }

    fn config() -> FalloutConfig {
        FalloutConfig {
            integration_step: Micros::from_millis(10),
            max_flight_time: Micros::from_seconds(10),
            max_total_steps: 100_000,
            max_impacts: 10_000,
            ground_altitude: Millimeters::ZERO,
            horizontal_margin: Millimeters::new(500),
        }
    }

    #[test]
    fn wind_profile_interpolates_and_clamps() {
        let profile = WindProfile::new(vec![
            WindLayer {
                altitude: Millimeters::ZERO,
                velocity: WindVelocity {
                    east: MmPerSec::ZERO,
                    north: MmPerSec::new(1_000),
                },
            },
            WindLayer {
                altitude: Millimeters::new(10_000),
                velocity: WindVelocity {
                    east: MmPerSec::new(10_000),
                    north: MmPerSec::new(-1_000),
                },
            },
        ])
        .unwrap();
        assert_eq!(
            profile.velocity_at(Millimeters::new(5_000)).unwrap(),
            WindVelocity {
                east: MmPerSec::new(5_000),
                north: MmPerSec::ZERO,
            }
        );
        assert_eq!(
            profile.velocity_at(Millimeters::new(-1)).unwrap(),
            profile.layers()[0].velocity
        );
        assert_eq!(
            profile.velocity_at(Millimeters::new(20_000)).unwrap(),
            profile.layers()[1].velocity
        );
    }

    #[test]
    fn invalid_wind_profiles_are_rejected() {
        assert!(matches!(
            WindProfile::new(Vec::new()),
            Err(FalloutError::InvalidWindProfile { .. })
        ));
        let duplicate = WindLayer {
            altitude: Millimeters::ZERO,
            velocity: WindVelocity::CALM,
        };
        assert!(matches!(
            WindProfile::new(vec![duplicate, duplicate]),
            Err(FalloutError::InvalidWindProfile { .. })
        ));
    }

    #[test]
    fn fixed_step_vacuum_matches_constant_gravity() {
        let initial = state(
            5_000,
            Velocity3 {
                x: MmPerSec::new(1_000),
                y: MmPerSec::new(-2_000),
                z: MmPerSec::new(10_000),
            },
        );
        let atmospheric = propagate_in_atmosphere(
            initial,
            Micros::from_seconds(1),
            &WindProfile::calm(),
            DragModel::None,
            Micros::from_millis(10),
        )
        .unwrap();
        let analytic = crate::propagate(initial, Micros::from_seconds(1)).unwrap();
        assert_eq!(atmospheric.at, analytic.at);
        assert_eq!(atmospheric.velocity, analytic.velocity);
        assert_eq!(atmospheric.position.x, analytic.position.x);
        assert_eq!(atmospheric.position.y, analytic.position.y);
        assert!((atmospheric.position.z.get() - analytic.position.z.get()).abs() <= 1);
    }

    #[test]
    fn quadratic_drag_and_wind_change_trajectory() {
        let initial = state(
            10_000,
            Velocity3 {
                x: MmPerSec::ZERO,
                y: MmPerSec::ZERO,
                z: MmPerSec::ZERO,
            },
        );
        let east_wind = WindProfile::new(vec![WindLayer {
            altitude: Millimeters::ZERO,
            velocity: WindVelocity {
                east: MmPerSec::new(5_000),
                north: MmPerSec::ZERO,
            },
        }])
        .unwrap();
        let after = propagate_in_atmosphere(
            initial,
            Micros::from_seconds(1),
            &east_wind,
            DragModel::Quadratic {
                terminal_velocity: MmPerSec::new(20_000),
            },
            Micros::from_millis(10),
        )
        .unwrap();
        assert!(after.position.x > initial.position.x);
        assert!(after.velocity.x.get() > 0);
        assert!(after.velocity.z.get() > -GRAVITY_MM_PER_SEC2);
    }

    #[test]
    fn default_drag_integration_is_close_to_a_half_step_run() {
        let initial = state(
            20_000,
            Velocity3 {
                x: MmPerSec::new(8_000),
                y: MmPerSec::new(-3_000),
                z: MmPerSec::new(12_000),
            },
        );
        let wind = WindProfile::new(vec![WindLayer {
            altitude: Millimeters::ZERO,
            velocity: WindVelocity {
                east: MmPerSec::new(4_000),
                north: MmPerSec::new(2_000),
            },
        }])
        .unwrap();
        let drag = DragModel::Quadratic {
            terminal_velocity: MmPerSec::new(20_000),
        };
        let default_step =
            propagate_in_atmosphere(initial, Micros::from_seconds(2), &wind, drag, DEFAULT_STEP)
                .unwrap();
        let half_step = propagate_in_atmosphere(
            initial,
            Micros::from_seconds(2),
            &wind,
            drag,
            Micros::from_millis(10),
        )
        .unwrap();
        assert!((default_step.position.x.get() - half_step.position.x.get()).abs() <= 20);
        assert!((default_step.position.y.get() - half_step.position.y.get()).abs() <= 20);
        assert!((default_step.position.z.get() - half_step.position.z.get()).abs() <= 40);
        assert!((default_step.velocity.z.get() - half_step.velocity.z.get()).abs() <= 40);
    }

    #[test]
    fn report_contains_impacts_buffer_and_provenance() {
        let initial = state(
            1_000,
            Velocity3 {
                x: MmPerSec::new(1_000),
                y: MmPerSec::new(-500),
                z: MmPerSec::ZERO,
            },
        );
        let report = analyze_fallout(
            &simulation(&[initial]),
            &WindProfile::calm(),
            DragModel::None,
            config(),
        )
        .unwrap();
        assert_eq!(report.ruleset, FALLOUT_RULESET_VERSION);
        assert_eq!(report.ballistic_model, crate::MODEL_VERSION);
        assert_eq!(report.disclaimer, FALLOUT_DISCLAIMER);
        assert!(report.total_integration_steps > 0);
        let burst = &report.bursts[0];
        assert_eq!(burst.impacts.len(), 1);
        let impact = &burst.impacts[0];
        assert_eq!(impact.position.z, Millimeters::ZERO);
        assert!(impact.flight_time > Micros::from_millis(400));
        assert!(impact.flight_time < Micros::from_millis(500));
        let envelope = burst.envelope.unwrap();
        assert_eq!(
            envelope.buffered.min_x,
            Millimeters::new(envelope.observed.min_x.get() - 500)
        );
        assert_eq!(
            envelope.buffered.max_y,
            Millimeters::new(envelope.observed.max_y.get() + 500)
        );

        let json = serde_json::to_value(report).unwrap();
        assert_eq!(json["ruleset"], FALLOUT_RULESET_VERSION);
        assert_eq!(json["config"]["horizontal_margin"], 500);
    }

    #[test]
    fn wind_with_drag_moves_fallout_downwind() {
        let initial = state(
            5_000,
            Velocity3 {
                x: MmPerSec::ZERO,
                y: MmPerSec::ZERO,
                z: MmPerSec::ZERO,
            },
        );
        let wind = WindProfile::new(vec![WindLayer {
            altitude: Millimeters::ZERO,
            velocity: WindVelocity {
                east: MmPerSec::new(10_000),
                north: MmPerSec::ZERO,
            },
        }])
        .unwrap();
        let calm = analyze_fallout(
            &simulation(&[initial]),
            &WindProfile::calm(),
            DragModel::Quadratic {
                terminal_velocity: MmPerSec::new(15_000),
            },
            config(),
        )
        .unwrap();
        let windy = analyze_fallout(
            &simulation(&[initial]),
            &wind,
            DragModel::Quadratic {
                terminal_velocity: MmPerSec::new(15_000),
            },
            config(),
        )
        .unwrap();
        assert!(windy.bursts[0].impacts[0].position.x > calm.bursts[0].impacts[0].position.x);
        let impact = &windy.bursts[0].impacts[0];
        assert_eq!(
            (
                impact.at.get(),
                impact.position.x.get(),
                impact.position.y.get(),
                impact.velocity.x.get(),
                impact.velocity.z.get(),
            ),
            // Golden integration vector for FALLOUT_RULESET_VERSION.
            (3_084_418, 3_112, 2_000, 3_668, -8_523)
        );
    }

    #[test]
    fn empty_burst_has_no_envelope() {
        let report = analyze_fallout(
            &simulation(&[]),
            &WindProfile::calm(),
            DragModel::None,
            config(),
        )
        .unwrap();
        assert!(report.bursts[0].impacts.is_empty());
        assert!(report.bursts[0].envelope.is_none());
    }

    #[test]
    fn invalid_drag_and_config_are_rejected() {
        let initial = state(1_000, Velocity3::ZERO);
        let invalid_drag = DragModel::Quadratic {
            terminal_velocity: MmPerSec::ZERO,
        };
        assert!(matches!(
            analyze_fallout(
                &simulation(&[initial]),
                &WindProfile::calm(),
                invalid_drag,
                config()
            ),
            Err(FalloutError::InvalidDragModel { .. })
        ));

        let mut invalid = config();
        invalid.integration_step = Micros::ZERO;
        assert!(matches!(
            analyze_fallout(
                &simulation(&[initial]),
                &WindProfile::calm(),
                DragModel::None,
                invalid
            ),
            Err(FalloutError::InvalidConfig { .. })
        ));
        invalid = config();
        invalid.horizontal_margin = Millimeters::new(-1);
        assert!(matches!(
            analyze_fallout(
                &simulation(&[initial]),
                &WindProfile::calm(),
                DragModel::None,
                invalid
            ),
            Err(FalloutError::InvalidConfig { .. })
        ));

        invalid = config();
        invalid.max_impacts = 0;
        assert!(matches!(
            analyze_fallout(
                &simulation(&[initial]),
                &WindProfile::calm(),
                DragModel::None,
                invalid
            ),
            Err(FalloutError::InvalidConfig { .. })
        ));
    }

    #[test]
    fn propagation_and_impact_limits_are_checked_before_work() {
        let initial = state(1_000, Velocity3::ZERO);
        assert!(matches!(
            propagate_in_atmosphere(
                initial,
                Micros::new(DEFAULT_MAX_TOTAL_STEPS + 1),
                &WindProfile::calm(),
                DragModel::None,
                Micros::new(1),
            ),
            Err(FalloutError::StepLimitExceeded { .. })
        ));

        let mut limited = config();
        limited.max_impacts = 1;
        assert!(matches!(
            analyze_fallout(
                &simulation(&[initial, initial]),
                &WindProfile::calm(),
                DragModel::None,
                limited,
            ),
            Err(FalloutError::ImpactLimitExceeded {
                requested: 2,
                limit: 1,
            })
        ));
    }

    #[test]
    fn below_ground_no_impact_and_step_limits_are_explicit() {
        let mut limited = config();
        let below = state(-1, Velocity3::ZERO);
        assert!(matches!(
            analyze_fallout(
                &simulation(&[below]),
                &WindProfile::calm(),
                DragModel::None,
                limited
            ),
            Err(FalloutError::InitialStateBelowGround { .. })
        ));

        limited.max_flight_time = Micros::from_millis(10);
        let rising = state(
            1_000,
            Velocity3 {
                x: MmPerSec::ZERO,
                y: MmPerSec::ZERO,
                z: MmPerSec::new(10_000),
            },
        );
        assert!(matches!(
            analyze_fallout(
                &simulation(&[rising]),
                &WindProfile::calm(),
                DragModel::None,
                limited
            ),
            Err(FalloutError::NoGroundImpact { .. })
        ));

        limited = config();
        limited.max_total_steps = 1;
        assert!(matches!(
            analyze_fallout(
                &simulation(&[rising]),
                &WindProfile::calm(),
                DragModel::None,
                limited
            ),
            Err(FalloutError::StepLimitExceeded { limit: 1 })
        ));
    }

    #[test]
    fn particle_already_on_ground_impacts_without_steps() {
        let initial = state(0, Velocity3::ZERO);
        let report = analyze_fallout(
            &simulation(&[initial]),
            &WindProfile::calm(),
            DragModel::None,
            config(),
        )
        .unwrap();
        let impact = &report.bursts[0].impacts[0];
        assert_eq!(impact.flight_time, Micros::ZERO);
        assert_eq!(impact.integration_steps, 0);
    }

    #[test]
    fn weakly_rising_particle_cannot_step_through_ground() {
        let initial = state(
            0,
            Velocity3 {
                x: MmPerSec::ZERO,
                y: MmPerSec::ZERO,
                z: MmPerSec::new(1),
            },
        );
        let mut coarse = config();
        coarse.integration_step = Micros::from_millis(20);
        let report = analyze_fallout(
            &simulation(&[initial]),
            &WindProfile::calm(),
            DragModel::None,
            coarse,
        )
        .unwrap();
        let impact = &report.bursts[0].impacts[0];
        assert_eq!(impact.position.z, Millimeters::ZERO);
        assert_eq!(impact.flight_time, Micros::ZERO);
        assert_eq!(impact.integration_steps, 1);
    }

    #[test]
    fn committed_demo_produces_a_complete_fallout_report() {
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
        let simulation = crate::simulate_cue(cue, effect, position).unwrap();
        assert_eq!(simulation.burst_particle_count().unwrap(), 240);
        let report = analyze_fallout(
            &simulation,
            &WindProfile::calm(),
            DragModel::Quadratic {
                terminal_velocity: MmPerSec::new(20_000),
            },
            FalloutConfig::new(Millimeters::ZERO, Millimeters::new(10_000)),
        )
        .unwrap();
        assert_eq!(report.bursts.len(), 1);
        assert_eq!(report.bursts[0].impacts.len(), 240);
        assert_eq!(report.impact_count().unwrap(), 240);
        assert!(report.bursts[0].envelope.is_some());
        assert!(
            report.bursts[0]
                .impacts
                .iter()
                .all(|impact| impact.position.z == Millimeters::ZERO)
        );
    }
}
