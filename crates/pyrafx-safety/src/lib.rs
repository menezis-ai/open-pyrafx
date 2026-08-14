//! Deterministic, show-wide safety-plan decision support.
//!
//! M3-C connects the versioned ballistic and fallout models to declared site
//! polygons. It deliberately produces only [`PlanDisposition::Blocked`] or
//! [`PlanDisposition::ReadyForHumanReview`]: a qualified person remains
//! responsible for site measurements, regulatory distances and approval.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use pyrafx_model::{Id, Point2, PyraFile, SafetyZone, SafetyZoneKind};
use pyrafx_physics::{
    Bounds2, DragModel, FalloutConfig, FalloutError, FalloutReport, PhysicsError, WindProfile,
    analyze_fallout, simulate_cue, validate_fallout_inputs,
};
use pyrafx_validation::{Diagnostic, Severity, validate};
use serde::Serialize;
use sha2::{Digest, Sha256};
use thiserror::Error;

/// Stable identifier for M3-C plan checks and report semantics.
pub const SAFETY_PLAN_RULESET_VERSION: &str = "pyrafx-safety-plan-v1";

/// Warning embedded in every safety plan.
pub const SAFETY_PLAN_DISCLAIMER: &str = "Decision-support only; this plan is not a regulatory approval, certification, safety distance, or firing instruction. A qualified responsible person must validate it against the real site, current conditions, product evidence, and applicable law.";

const MAX_CUES: usize = 10_000;
const MAX_ZONE_VERTICES: usize = 2_048;

const REQUIRED_HUMAN_ACTIONS: [&str; 5] = [
    "A qualified responsible person must validate every distance and the complete site plan.",
    "Measure the real site and confirm that coordinates, boundaries, barriers, and public exclusion match the document.",
    "Measure current wind conditions and confirm that the declared wind profile, aerodynamic evidence, ground plane, and margin remain conservative.",
    "Verify product instructions, classifications, batch evidence, local authority requirements, and insurance before use.",
    "Establish and verify water points, emergency reception and access, communications, storage, setup, firing, and cleanup procedures outside this model.",
];

const LIMITATIONS: [&str; 6] = [
    "Flat ground plane; terrain, buildings, obstacles, ricochet, bounce, and collision are not modeled.",
    "Point particles with a caller-supplied terminal velocity; debris shape changes and article failure modes are not modeled.",
    "A buffered axis-aligned envelope is checked, not a probabilistic confidence region or a statutory distance.",
    "Each cue envelope must fit inside one declared fallout or exclusion polygon; polygon unions are not inferred.",
    "Safety-zone contact is inclusive: touching an audience boundary counts as an intersection.",
    "This report does not create a complete administrative dossier or replace competent-authority review.",
];

/// Final machine disposition. There is intentionally no `approved` state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanDisposition {
    /// At least one error-severity finding must be resolved.
    Blocked,
    /// Automated checks passed, but qualified human review is still required.
    ReadyForHumanReview,
}

/// Severity of one plan-specific finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanSeverity {
    /// Blocks the plan from reaching human-review-ready state.
    Error,
    /// Missing or suspicious context that requires attention.
    Warning,
}

/// Stable, auditable safety-plan finding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlanFinding {
    /// Stable rule code (`S001` through `S009`).
    pub code: &'static str,
    /// Finding severity.
    pub severity: PlanSeverity,
    /// Human-readable explanation.
    pub message: String,
    /// Cue involved, when the finding is cue-specific.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cue_id: Option<Id>,
    /// Zone involved, when one specific polygon is relevant.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zone_id: Option<Id>,
}

/// Inputs that must be retained to reproduce the plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SafetyPlanAssumptions {
    /// Complete wind profile used for every cue.
    pub wind: WindProfile,
    /// Drag approximation used for every cue.
    pub drag: DragModel,
    /// Show-wide integration, impact, ground and buffer policy.
    pub fallout: FalloutConfig,
}

/// Stable show-level counts and provenance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ShowSafetySummary {
    /// Show identifier from the source document.
    pub show_id: Id,
    /// Human-readable show name.
    pub show_name: String,
    /// Source `.pyra` format version.
    pub source_format_version: String,
    /// Lowercase SHA-256 of the complete canonical source document.
    pub source_canonical_sha256: String,
    /// Cues declared by the document.
    pub cue_count: usize,
    /// Cues processed by this plan.
    pub analyzed_cue_count: usize,
    /// Ground impacts materialized across the show.
    pub impact_count: u64,
    /// Integration steps consumed across the show.
    pub total_integration_steps: u64,
}

/// Fallout and zone-check context for one cue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CueSafetyAnalysis {
    /// Cue identifier.
    pub cue_id: Id,
    /// Firing position identifier.
    pub position_id: Id,
    /// Firing point projected onto the site plan.
    pub firing_point: Point2,
    /// Union of this cue's buffered burst bounds, if it emitted particles.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub buffered_envelope: Option<Bounds2>,
    /// Complete reproducible M3-B output.
    pub fallout: FalloutReport,
}

/// Reproducible M3-C safety plan for one complete show.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SafetyPlan {
    /// Safety-plan ruleset identifier.
    pub ruleset: &'static str,
    /// Mandatory decision-support boundary.
    pub disclaimer: &'static str,
    /// Automated outcome; never an approval.
    pub disposition: PlanDisposition,
    /// Show-level counts.
    pub show: ShowSafetySummary,
    /// Complete caller-supplied model and policy inputs.
    pub assumptions: SafetyPlanAssumptions,
    /// Non-blocking semantic-validation diagnostics retained from the source.
    pub validation_warnings: Vec<Diagnostic>,
    /// Cue analyses in source-document order.
    pub cues: Vec<CueSafetyAnalysis>,
    /// Union of all buffered cue bounds, when any impact was produced.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub aggregate_buffered_envelope: Option<Bounds2>,
    /// Findings in stable global-then-cue order.
    pub findings: Vec<PlanFinding>,
    /// Checks that software cannot complete.
    pub required_human_actions: Vec<&'static str>,
    /// Explicit model and report limitations.
    pub limitations: Vec<&'static str>,
}

impl SafetyPlan {
    /// Serializes the plan with sorted keys, NFC strings and a trailing LF.
    pub fn to_json_string(&self) -> Result<String, pyrafx_model::ModelError> {
        pyrafx_model::canonical::to_canonical_string(self)
    }

    /// Renders a deterministic, review-oriented Markdown summary.
    pub fn render_markdown(&self) -> String {
        let mut out = String::new();
        let status = match self.disposition {
            PlanDisposition::Blocked => "BLOCKED",
            PlanDisposition::ReadyForHumanReview => "READY FOR HUMAN REVIEW",
        };
        let _ = writeln!(
            out,
            "# PyraFX safety plan — {}",
            one_line(&self.show.show_name)
        );
        let _ = writeln!(out, "\n**Disposition: {status}**\n");
        let _ = writeln!(out, "> ⚠️ {}\n", self.disclaimer);
        let _ = writeln!(out, "- Ruleset: `{}`", self.ruleset);
        let _ = writeln!(out, "- Show ID: `{}`", self.show.show_id);
        let _ = writeln!(
            out,
            "- Source canonical SHA-256: `{}`",
            self.show.source_canonical_sha256
        );
        let _ = writeln!(
            out,
            "- Cues analyzed: {}/{}",
            self.show.analyzed_cue_count, self.show.cue_count
        );
        let _ = writeln!(out, "- Ground impacts: {}", self.show.impact_count);
        let _ = writeln!(
            out,
            "- Integration steps: {}",
            self.show.total_integration_steps
        );
        if let Some(bounds) = self.aggregate_buffered_envelope {
            let _ = writeln!(
                out,
                "- Aggregate buffered bounds: x {}..{} mm, y {}..{} mm",
                bounds.min_x.get(),
                bounds.max_x.get(),
                bounds.min_y.get(),
                bounds.max_y.get()
            );
        } else {
            let _ = writeln!(out, "- Aggregate buffered bounds: none");
        }

        out.push_str("\n## Assumptions\n\n");
        let _ = writeln!(
            out,
            "- Ballistic/fallout model: `{}`",
            pyrafx_physics::FALLOUT_RULESET_VERSION
        );
        let _ = writeln!(out, "- Drag: {}", drag_label(self.assumptions.drag));
        let _ = writeln!(
            out,
            "- Wind layers: {}",
            self.assumptions.wind.layers().len()
        );
        let _ = writeln!(
            out,
            "- Ground altitude: {} mm",
            self.assumptions.fallout.ground_altitude.get()
        );
        let _ = writeln!(
            out,
            "- Horizontal margin: {} mm",
            self.assumptions.fallout.horizontal_margin.get()
        );
        let _ = writeln!(
            out,
            "- Integration step: {} µs",
            self.assumptions.fallout.integration_step.get()
        );
        let _ = writeln!(
            out,
            "- Maximum flight: {} µs",
            self.assumptions.fallout.max_flight_time.get()
        );

        out.push_str("\n## Findings\n\n");
        if self.findings.is_empty() {
            out.push_str("No automated zone finding. Human review remains mandatory.\n");
        } else {
            for finding in &self.findings {
                let severity = match finding.severity {
                    PlanSeverity::Error => "ERROR",
                    PlanSeverity::Warning => "WARNING",
                };
                let cue = finding
                    .cue_id
                    .map_or_else(String::new, |id| format!("; cue `{id}`"));
                let zone = finding
                    .zone_id
                    .map_or_else(String::new, |id| format!("; zone `{id}`"));
                let _ = writeln!(
                    out,
                    "- **{severity} {}**{cue}{zone}: {}",
                    finding.code, finding.message
                );
            }
        }

        out.push_str("\n## Cue envelopes\n\n");
        out.push_str("| Cue | Position | Buffered bounds (mm) | Impacts | Steps |\n");
        out.push_str("| --- | --- | --- | ---: | ---: |\n");
        for cue in &self.cues {
            let bounds = cue.buffered_envelope.map_or_else(
                || "none".to_owned(),
                |b| {
                    format!(
                        "x {}..{}, y {}..{}",
                        b.min_x.get(),
                        b.max_x.get(),
                        b.min_y.get(),
                        b.max_y.get()
                    )
                },
            );
            let impacts: usize = cue
                .fallout
                .bursts
                .iter()
                .map(|burst| burst.impacts.len())
                .sum();
            let _ = writeln!(
                out,
                "| `{}` | `{}` | {} | {} | {} |",
                cue.cue_id, cue.position_id, bounds, impacts, cue.fallout.total_integration_steps
            );
        }

        out.push_str("\n## Mandatory human actions\n\n");
        for action in &self.required_human_actions {
            let _ = writeln!(out, "- {action}");
        }
        out.push_str("\n## Limitations\n\n");
        for limitation in &self.limitations {
            let _ = writeln!(out, "- {limitation}");
        }
        out
    }
}

/// Failures that prevent a trustworthy plan from being produced.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SafetyPlanError {
    /// Existing semantic validation errors must be resolved first.
    #[error("document validation failed with {error_count} error(s)")]
    InvalidDocument {
        /// Number of blocking source diagnostics.
        error_count: usize,
    },
    /// Show size exceeded the explicit planner limit.
    #[error("safety-plan cue limit exceeded: requested {requested}, limit {limit}")]
    TooManyCues {
        /// Source cue count.
        requested: usize,
        /// Planner maximum.
        limit: usize,
    },
    /// A validated reference could not be resolved defensively.
    #[error("cue {cue_id} references missing {kind} {referenced_id}")]
    MissingReference {
        /// Cue carrying the reference.
        cue_id: Id,
        /// Referenced entity kind.
        kind: &'static str,
        /// Referenced identifier.
        referenced_id: Id,
    },
    /// A safety polygon is ambiguous or outside planner limits.
    #[error("invalid safety-zone geometry for {zone_id}: {reason}")]
    InvalidZoneGeometry {
        /// Invalid zone.
        zone_id: Id,
        /// Stable human-readable reason.
        reason: &'static str,
    },
    /// Checked geometry or aggregation arithmetic overflowed.
    #[error("integer overflow in {operation}")]
    ArithmeticOverflow {
        /// Calculation that overflowed.
        operation: &'static str,
    },
    /// The already-parsed source could not be canonicalized for fingerprinting.
    #[error("cannot canonicalize source document: {reason}")]
    SourceSerialization {
        /// Serialization failure reported by the model layer.
        reason: String,
    },
    /// Deterministic ballistic simulation failed.
    #[error(transparent)]
    Physics(#[from] PhysicsError),
    /// Fallout integration failed.
    #[error(transparent)]
    Fallout(#[from] FalloutError),
}

/// Generates a complete show-wide safety plan with explicit assumptions.
pub fn generate_safety_plan(
    doc: &PyraFile,
    wind: &WindProfile,
    drag: DragModel,
    fallout_config: FalloutConfig,
) -> Result<SafetyPlan, SafetyPlanError> {
    let validation = validate(doc);
    if !validation.is_valid() {
        return Err(SafetyPlanError::InvalidDocument {
            error_count: validation.error_count(),
        });
    }
    if doc.cues.len() > MAX_CUES {
        return Err(SafetyPlanError::TooManyCues {
            requested: doc.cues.len(),
            limit: MAX_CUES,
        });
    }
    let canonical_source =
        doc.to_canonical_string()
            .map_err(|error| SafetyPlanError::SourceSerialization {
                reason: error.to_string(),
            })?;
    let source_canonical_sha256 = Sha256::digest(canonical_source.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    validate_fallout_inputs(drag, fallout_config)?;
    for zone in &doc.safety_zones {
        validate_polygon(zone)?;
    }

    let effects: BTreeMap<Id, _> = doc
        .effects
        .iter()
        .map(|effect| (effect.id, effect))
        .collect();
    let positions: BTreeMap<Id, _> = doc
        .positions
        .iter()
        .map(|position| (position.id, position))
        .collect();
    let fallout_zones: Vec<_> = zones_of_kind(doc, SafetyZoneKind::Fallout).collect();
    let audience_zones: Vec<_> = zones_of_kind(doc, SafetyZoneKind::Audience).collect();
    let firing_zones: Vec<_> = zones_of_kind(doc, SafetyZoneKind::Firing).collect();
    let exclusion_zones: Vec<_> = zones_of_kind(doc, SafetyZoneKind::Exclusion).collect();

    let mut findings = global_findings(
        fallout_zones.is_empty(),
        audience_zones.is_empty(),
        firing_zones.is_empty(),
        exclusion_zones.is_empty(),
    );
    let mut cues = Vec::with_capacity(doc.cues.len());
    let mut aggregate = None;
    let mut impact_count = 0_u64;
    let mut total_steps = 0_u64;

    for cue in &doc.cues {
        let effect = effects
            .get(&cue.effect_id)
            .ok_or(SafetyPlanError::MissingReference {
                cue_id: cue.id,
                kind: "effect",
                referenced_id: cue.effect_id,
            })?;
        let position =
            positions
                .get(&cue.position_id)
                .ok_or(SafetyPlanError::MissingReference {
                    cue_id: cue.id,
                    kind: "position",
                    referenced_id: cue.position_id,
                })?;
        let simulation = simulate_cue(cue, effect, position)?;
        let requested_impacts = simulation
            .articles
            .iter()
            .flat_map(|article| &article.events)
            .try_fold(0_u64, |total, event| {
                let count = match event {
                    pyrafx_physics::PhysicsEvent::Burst { particles, .. } => {
                        u64::try_from(particles.len()).map_err(|_| {
                            SafetyPlanError::ArithmeticOverflow {
                                operation: "requested show impact count",
                            }
                        })?
                    }
                    pyrafx_physics::PhysicsEvent::Launch { .. } => 0,
                };
                total
                    .checked_add(count)
                    .ok_or(SafetyPlanError::ArithmeticOverflow {
                        operation: "requested show impact count",
                    })
            })?;
        let requested_show_impacts = impact_count.checked_add(requested_impacts).ok_or(
            SafetyPlanError::ArithmeticOverflow {
                operation: "requested show impact count",
            },
        )?;
        if requested_show_impacts > fallout_config.max_impacts {
            return Err(FalloutError::ImpactLimitExceeded {
                requested: requested_show_impacts,
                limit: fallout_config.max_impacts,
            }
            .into());
        }
        let mut cue_config = fallout_config;
        let remaining_steps = fallout_config
            .max_total_steps
            .checked_sub(total_steps)
            .ok_or(SafetyPlanError::ArithmeticOverflow {
                operation: "remaining show-wide integration steps",
            })?;
        let remaining_impacts = fallout_config.max_impacts.checked_sub(impact_count).ok_or(
            SafetyPlanError::ArithmeticOverflow {
                operation: "remaining show-wide impacts",
            },
        )?;
        cue_config.max_total_steps = remaining_steps.max(1);
        cue_config.max_impacts = remaining_impacts.max(1);
        let fallout = match analyze_fallout(&simulation, wind, drag, cue_config) {
            Ok(fallout) => fallout,
            Err(FalloutError::StepLimitExceeded { .. }) => {
                return Err(FalloutError::StepLimitExceeded {
                    limit: fallout_config.max_total_steps,
                }
                .into());
            }
            Err(error) => return Err(error.into()),
        };
        if fallout.total_integration_steps > remaining_steps {
            return Err(FalloutError::StepLimitExceeded {
                limit: fallout_config.max_total_steps,
            }
            .into());
        }
        let cue_impacts = fallout.bursts.iter().try_fold(0_u64, |total, burst| {
            let count = u64::try_from(burst.impacts.len()).map_err(|_| {
                SafetyPlanError::ArithmeticOverflow {
                    operation: "cue impact count",
                }
            })?;
            total
                .checked_add(count)
                .ok_or(SafetyPlanError::ArithmeticOverflow {
                    operation: "cue impact count",
                })
        })?;
        impact_count =
            impact_count
                .checked_add(cue_impacts)
                .ok_or(SafetyPlanError::ArithmeticOverflow {
                    operation: "show impact count",
                })?;
        total_steps = total_steps
            .checked_add(fallout.total_integration_steps)
            .ok_or(SafetyPlanError::ArithmeticOverflow {
                operation: "show integration step count",
            })?;
        let cue_envelope = fallout
            .bursts
            .iter()
            .filter_map(|burst| burst.envelope.map(|e| e.buffered))
            .fold(None, |bounds, next| Some(merge_bounds(bounds, next)));
        if let Some(bounds) = cue_envelope {
            aggregate = Some(merge_bounds(aggregate, bounds));
            cue_zone_findings(
                &mut findings,
                cue.id,
                Point2 {
                    x: position.coordinates.x,
                    y: position.coordinates.y,
                },
                bounds,
                &fallout_zones,
                &audience_zones,
                &firing_zones,
                &exclusion_zones,
            )?;
        } else if !firing_zones.is_empty()
            && !firing_zones.iter().try_fold(false, |inside, zone| {
                Ok::<_, SafetyPlanError>(
                    inside
                        || point_in_polygon(
                            Point2 {
                                x: position.coordinates.x,
                                y: position.coordinates.y,
                            },
                            &zone.polygon,
                        )?,
                )
            })?
        {
            findings.push(finding(
                "S006",
                PlanSeverity::Error,
                format!(
                    "firing position {} is outside every declared firing zone",
                    position.id
                ),
                Some(cue.id),
                None,
            ));
        }
        cues.push(CueSafetyAnalysis {
            cue_id: cue.id,
            position_id: position.id,
            firing_point: Point2 {
                x: position.coordinates.x,
                y: position.coordinates.y,
            },
            buffered_envelope: cue_envelope,
            fallout,
        });
    }

    if aggregate.is_none() {
        findings.push(finding(
            "S009",
            PlanSeverity::Error,
            "the show produced no buffered fallout envelope; fallout separation cannot be assessed"
                .to_owned(),
            None,
            None,
        ));
    }
    let disposition = if findings
        .iter()
        .any(|finding| finding.severity == PlanSeverity::Error)
    {
        PlanDisposition::Blocked
    } else {
        PlanDisposition::ReadyForHumanReview
    };
    Ok(SafetyPlan {
        ruleset: SAFETY_PLAN_RULESET_VERSION,
        disclaimer: SAFETY_PLAN_DISCLAIMER,
        disposition,
        show: ShowSafetySummary {
            show_id: doc.show.id,
            show_name: doc.show.name.clone(),
            source_format_version: doc.format_version.clone(),
            source_canonical_sha256,
            cue_count: doc.cues.len(),
            analyzed_cue_count: cues.len(),
            impact_count,
            total_integration_steps: total_steps,
        },
        assumptions: SafetyPlanAssumptions {
            wind: wind.clone(),
            drag,
            fallout: fallout_config,
        },
        validation_warnings: validation
            .diagnostics
            .into_iter()
            .filter(|d| d.severity == Severity::Warning)
            .collect(),
        cues,
        aggregate_buffered_envelope: aggregate,
        findings,
        required_human_actions: REQUIRED_HUMAN_ACTIONS.to_vec(),
        limitations: LIMITATIONS.to_vec(),
    })
}

fn global_findings(
    no_fallout: bool,
    no_audience: bool,
    no_firing: bool,
    no_exclusion: bool,
) -> Vec<PlanFinding> {
    let mut findings = Vec::new();
    if no_fallout {
        findings.push(finding(
            "S001",
            PlanSeverity::Error,
            "no fallout safety zone is declared".to_owned(),
            None,
            None,
        ));
    }
    if no_audience {
        findings.push(finding(
            "S004",
            PlanSeverity::Warning,
            "no audience zone is declared; public separation cannot be checked".to_owned(),
            None,
            None,
        ));
    }
    if no_firing {
        findings.push(finding(
            "S005",
            PlanSeverity::Warning,
            "no firing zone is declared; firing-position containment cannot be checked".to_owned(),
            None,
            None,
        ));
    }
    if no_exclusion {
        findings.push(finding(
            "S007",
            PlanSeverity::Warning,
            "no exclusion zone is declared; exclusion containment cannot be checked".to_owned(),
            None,
            None,
        ));
    }
    findings
}

#[allow(clippy::too_many_arguments)]
fn cue_zone_findings(
    findings: &mut Vec<PlanFinding>,
    cue_id: Id,
    firing_point: Point2,
    bounds: Bounds2,
    fallout_zones: &[&SafetyZone],
    audience_zones: &[&SafetyZone],
    firing_zones: &[&SafetyZone],
    exclusion_zones: &[&SafetyZone],
) -> Result<(), SafetyPlanError> {
    if !fallout_zones.is_empty() && !any_contains(bounds, fallout_zones)? {
        findings.push(finding(
            "S002",
            PlanSeverity::Error,
            "buffered fallout envelope is not contained in any single declared fallout zone"
                .to_owned(),
            Some(cue_id),
            None,
        ));
    }
    for zone in audience_zones {
        if bounds_intersects_polygon(bounds, &zone.polygon)? {
            findings.push(finding(
                "S003",
                PlanSeverity::Error,
                "buffered fallout envelope intersects or touches an audience zone".to_owned(),
                Some(cue_id),
                Some(zone.id),
            ));
        }
    }
    if !firing_zones.is_empty()
        && !firing_zones.iter().try_fold(false, |inside, zone| {
            Ok::<_, SafetyPlanError>(inside || point_in_polygon(firing_point, &zone.polygon)?)
        })?
    {
        findings.push(finding(
            "S006",
            PlanSeverity::Error,
            "firing position is outside every declared firing zone".to_owned(),
            Some(cue_id),
            None,
        ));
    }
    if !exclusion_zones.is_empty() && !any_contains(bounds, exclusion_zones)? {
        findings.push(finding(
            "S008",
            PlanSeverity::Error,
            "buffered fallout envelope is not contained in any single declared exclusion zone"
                .to_owned(),
            Some(cue_id),
            None,
        ));
    }
    Ok(())
}

fn finding(
    code: &'static str,
    severity: PlanSeverity,
    message: String,
    cue_id: Option<Id>,
    zone_id: Option<Id>,
) -> PlanFinding {
    PlanFinding {
        code,
        severity,
        message,
        cue_id,
        zone_id,
    }
}

fn zones_of_kind(doc: &PyraFile, kind: SafetyZoneKind) -> impl Iterator<Item = &SafetyZone> {
    doc.safety_zones
        .iter()
        .filter(move |zone| zone.kind == kind)
}

fn merge_bounds(current: Option<Bounds2>, next: Bounds2) -> Bounds2 {
    current.map_or(next, |current| Bounds2 {
        min_x: current.min_x.min(next.min_x),
        max_x: current.max_x.max(next.max_x),
        min_y: current.min_y.min(next.min_y),
        max_y: current.max_y.max(next.max_y),
    })
}

fn validate_polygon(zone: &SafetyZone) -> Result<(), SafetyPlanError> {
    let points = &zone.polygon;
    if points.len() < 3 {
        return Err(invalid_zone(
            zone.id,
            "at least three vertices are required",
        ));
    }
    if points.len() > MAX_ZONE_VERTICES {
        return Err(invalid_zone(zone.id, "vertex limit exceeded"));
    }
    if points
        .iter()
        .enumerate()
        .any(|(index, point)| *point == points[(index + 1) % points.len()])
    {
        return Err(invalid_zone(
            zone.id,
            "consecutive duplicate vertices are not allowed",
        ));
    }
    for first in 0..points.len() {
        for second in (first + 1)..points.len() {
            if second == first + 1 || (first == 0 && second == points.len() - 1) {
                continue;
            }
            if segments_intersect(
                points[first],
                points[(first + 1) % points.len()],
                points[second],
                points[(second + 1) % points.len()],
            )? {
                return Err(invalid_zone(
                    zone.id,
                    "polygon edges self-intersect or touch",
                ));
            }
        }
    }
    let mut twice_area = 0_i128;
    for index in 0..points.len() {
        let current = points[index];
        let next = points[(index + 1) % points.len()];
        let forward = i128::from(current.x.get())
            .checked_mul(i128::from(next.y.get()))
            .ok_or(SafetyPlanError::ArithmeticOverflow {
                operation: "polygon signed area",
            })?;
        let backward = i128::from(next.x.get())
            .checked_mul(i128::from(current.y.get()))
            .ok_or(SafetyPlanError::ArithmeticOverflow {
                operation: "polygon signed area",
            })?;
        twice_area = twice_area
            .checked_add(forward.checked_sub(backward).ok_or(
                SafetyPlanError::ArithmeticOverflow {
                    operation: "polygon signed area",
                },
            )?)
            .ok_or(SafetyPlanError::ArithmeticOverflow {
                operation: "polygon signed area",
            })?;
    }
    if twice_area == 0 {
        return Err(invalid_zone(zone.id, "polygon area must be non-zero"));
    }
    Ok(())
}

fn invalid_zone(zone_id: Id, reason: &'static str) -> SafetyPlanError {
    SafetyPlanError::InvalidZoneGeometry { zone_id, reason }
}

fn any_contains(bounds: Bounds2, zones: &[&SafetyZone]) -> Result<bool, SafetyPlanError> {
    zones.iter().try_fold(false, |contained, zone| {
        Ok(contained || bounds_contained_by_polygon(bounds, &zone.polygon)?)
    })
}

fn bounds_contained_by_polygon(
    bounds: Bounds2,
    polygon: &[Point2],
) -> Result<bool, SafetyPlanError> {
    let corners = bounds_corners(bounds);
    for corner in corners {
        if !point_in_polygon(corner, polygon)? {
            return Ok(false);
        }
    }
    if polygon
        .iter()
        .any(|point| point_strictly_inside_bounds(*point, bounds))
    {
        return Ok(false);
    }
    let rectangle_edges = polygon_edges(&corners);
    for index in 0..polygon.len() {
        let a = polygon[index];
        let b = polygon[(index + 1) % polygon.len()];
        for (c, d) in rectangle_edges {
            if segments_cross_properly(a, b, c, d)? {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

fn bounds_intersects_polygon(bounds: Bounds2, polygon: &[Point2]) -> Result<bool, SafetyPlanError> {
    let corners = bounds_corners(bounds);
    for corner in corners {
        if point_in_polygon(corner, polygon)? {
            return Ok(true);
        }
    }
    if polygon
        .iter()
        .any(|point| point_inside_bounds(*point, bounds))
    {
        return Ok(true);
    }
    let rectangle_edges = polygon_edges(&corners);
    for index in 0..polygon.len() {
        let a = polygon[index];
        let b = polygon[(index + 1) % polygon.len()];
        for (c, d) in rectangle_edges {
            if segments_intersect(a, b, c, d)? {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn bounds_corners(bounds: Bounds2) -> [Point2; 4] {
    [
        Point2 {
            x: bounds.min_x,
            y: bounds.min_y,
        },
        Point2 {
            x: bounds.max_x,
            y: bounds.min_y,
        },
        Point2 {
            x: bounds.max_x,
            y: bounds.max_y,
        },
        Point2 {
            x: bounds.min_x,
            y: bounds.max_y,
        },
    ]
}

fn polygon_edges(points: &[Point2; 4]) -> [(Point2, Point2); 4] {
    [
        (points[0], points[1]),
        (points[1], points[2]),
        (points[2], points[3]),
        (points[3], points[0]),
    ]
}

fn point_inside_bounds(point: Point2, bounds: Bounds2) -> bool {
    point.x >= bounds.min_x
        && point.x <= bounds.max_x
        && point.y >= bounds.min_y
        && point.y <= bounds.max_y
}

fn point_strictly_inside_bounds(point: Point2, bounds: Bounds2) -> bool {
    point.x > bounds.min_x
        && point.x < bounds.max_x
        && point.y > bounds.min_y
        && point.y < bounds.max_y
}

fn point_in_polygon(point: Point2, polygon: &[Point2]) -> Result<bool, SafetyPlanError> {
    let mut winding = 0_i32;
    for index in 0..polygon.len() {
        let a = polygon[index];
        let b = polygon[(index + 1) % polygon.len()];
        let orientation = orientation(a, b, point)?;
        if orientation == 0 && point_on_segment(point, a, b) {
            return Ok(true);
        }
        if a.y <= point.y {
            if b.y > point.y && orientation > 0 {
                winding += 1;
            }
        } else if b.y <= point.y && orientation < 0 {
            winding -= 1;
        }
    }
    Ok(winding != 0)
}

fn segments_intersect(a: Point2, b: Point2, c: Point2, d: Point2) -> Result<bool, SafetyPlanError> {
    let o1 = orientation(a, b, c)?;
    let o2 = orientation(a, b, d)?;
    let o3 = orientation(c, d, a)?;
    let o4 = orientation(c, d, b)?;
    Ok((o1 == 0 && point_on_segment(c, a, b))
        || (o2 == 0 && point_on_segment(d, a, b))
        || (o3 == 0 && point_on_segment(a, c, d))
        || (o4 == 0 && point_on_segment(b, c, d))
        || (o1 != o2 && o3 != o4))
}

fn segments_cross_properly(
    a: Point2,
    b: Point2,
    c: Point2,
    d: Point2,
) -> Result<bool, SafetyPlanError> {
    let o1 = orientation(a, b, c)?;
    let o2 = orientation(a, b, d)?;
    let o3 = orientation(c, d, a)?;
    let o4 = orientation(c, d, b)?;
    Ok(o1 != 0 && o2 != 0 && o3 != 0 && o4 != 0 && o1 != o2 && o3 != o4)
}

fn point_on_segment(point: Point2, a: Point2, b: Point2) -> bool {
    point.x >= a.x.min(b.x)
        && point.x <= a.x.max(b.x)
        && point.y >= a.y.min(b.y)
        && point.y <= a.y.max(b.y)
}

fn orientation(a: Point2, b: Point2, c: Point2) -> Result<i8, SafetyPlanError> {
    let ab_x = i128::from(b.x.get())
        .checked_sub(i128::from(a.x.get()))
        .ok_or(SafetyPlanError::ArithmeticOverflow {
            operation: "polygon orientation",
        })?;
    let ab_y = i128::from(b.y.get())
        .checked_sub(i128::from(a.y.get()))
        .ok_or(SafetyPlanError::ArithmeticOverflow {
            operation: "polygon orientation",
        })?;
    let ac_x = i128::from(c.x.get())
        .checked_sub(i128::from(a.x.get()))
        .ok_or(SafetyPlanError::ArithmeticOverflow {
            operation: "polygon orientation",
        })?;
    let ac_y = i128::from(c.y.get())
        .checked_sub(i128::from(a.y.get()))
        .ok_or(SafetyPlanError::ArithmeticOverflow {
            operation: "polygon orientation",
        })?;
    let left = ab_x
        .checked_mul(ac_y)
        .ok_or(SafetyPlanError::ArithmeticOverflow {
            operation: "polygon orientation",
        })?;
    let right = ab_y
        .checked_mul(ac_x)
        .ok_or(SafetyPlanError::ArithmeticOverflow {
            operation: "polygon orientation",
        })?;
    let cross = left
        .checked_sub(right)
        .ok_or(SafetyPlanError::ArithmeticOverflow {
            operation: "polygon orientation",
        })?;
    Ok(cross.signum() as i8)
}

fn drag_label(drag: DragModel) -> String {
    match drag {
        DragModel::None => "none".to_owned(),
        DragModel::Quadratic { terminal_velocity } => {
            format!(
                "quadratic, terminal velocity {} mm/s",
                terminal_velocity.get()
            )
        }
    }
}

fn one_line(value: &str) -> String {
    value.replace(['\r', '\n', '|'], " ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use pyrafx_model::{Extensions, Millimeters, SafetyZone};
    use pyrafx_physics::{WindProfile, WindVelocity};

    fn point(x: i64, y: i64) -> Point2 {
        Point2 {
            x: Millimeters::new(x),
            y: Millimeters::new(y),
        }
    }

    fn bounds(min_x: i64, max_x: i64, min_y: i64, max_y: i64) -> Bounds2 {
        Bounds2 {
            min_x: Millimeters::new(min_x),
            max_x: Millimeters::new(max_x),
            min_y: Millimeters::new(min_y),
            max_y: Millimeters::new(max_y),
        }
    }

    fn square() -> Vec<Point2> {
        vec![
            point(-10, -10),
            point(10, -10),
            point(10, 10),
            point(-10, 10),
        ]
    }

    fn rectangle(min_x: i64, max_x: i64, min_y: i64, max_y: i64) -> Vec<Point2> {
        vec![
            point(min_x, min_y),
            point(max_x, min_y),
            point(max_x, max_y),
            point(min_x, max_y),
        ]
    }

    fn zone(byte: u8, kind: SafetyZoneKind, polygon: Vec<Point2>) -> SafetyZone {
        SafetyZone {
            id: Id::from_uuid(pyrafx_model::Uuid::from_bytes([byte; 16])),
            kind,
            polygon,
            extensions: Extensions::new(),
        }
    }

    fn demo() -> PyraFile {
        PyraFile::parse(include_str!("../../../examples/demo.pyra")).unwrap()
    }

    fn plan(doc: &PyraFile) -> Result<SafetyPlan, SafetyPlanError> {
        generate_safety_plan(
            doc,
            &WindProfile::calm(),
            DragModel::Quadratic {
                terminal_velocity: pyrafx_model::MmPerSec::new(20_000),
            },
            FalloutConfig::new(Millimeters::ZERO, Millimeters::new(10_000)),
        )
    }

    #[test]
    fn point_membership_is_boundary_inclusive() {
        let polygon = square();
        assert!(point_in_polygon(point(0, 0), &polygon).unwrap());
        assert!(point_in_polygon(point(10, 0), &polygon).unwrap());
        assert!(!point_in_polygon(point(11, 0), &polygon).unwrap());
    }

    #[test]
    fn rectangle_intersection_is_boundary_inclusive() {
        let polygon = square();
        assert!(bounds_intersects_polygon(bounds(10, 20, -2, 2), &polygon).unwrap());
        assert!(!bounds_intersects_polygon(bounds(11, 20, -2, 2), &polygon).unwrap());
    }

    #[test]
    fn rectangle_containment_handles_equal_and_concave_polygons() {
        assert!(bounds_contained_by_polygon(bounds(-10, 10, -10, 10), &square()).unwrap());
        let concave = vec![
            point(-20, -20),
            point(20, -20),
            point(20, 20),
            point(0, 0),
            point(-20, 20),
        ];
        assert!(!bounds_contained_by_polygon(bounds(-10, 10, -10, 10), &concave).unwrap());
    }

    #[test]
    fn geometry_rejects_duplicates_self_intersection_and_zero_area() {
        let mut zone = SafetyZone {
            id: Id::from_uuid(pyrafx_model::Uuid::nil()),
            kind: SafetyZoneKind::Fallout,
            polygon: vec![point(0, 0), point(1, 0), point(1, 0)],
            extensions: Extensions::new(),
        };
        assert!(matches!(
            validate_polygon(&zone),
            Err(SafetyPlanError::InvalidZoneGeometry { .. })
        ));
        zone.polygon = vec![point(0, 0), point(10, 10), point(0, 10), point(10, 0)];
        assert!(matches!(
            validate_polygon(&zone),
            Err(SafetyPlanError::InvalidZoneGeometry { .. })
        ));
        zone.polygon = vec![point(0, 0), point(10, 0), point(20, 0)];
        assert!(matches!(
            validate_polygon(&zone),
            Err(SafetyPlanError::InvalidZoneGeometry { .. })
        ));
    }

    #[test]
    fn demo_plan_is_deterministic_and_never_approved() {
        let first = plan(&demo()).unwrap();
        let second = plan(&demo()).unwrap();
        assert_eq!(first, second);
        assert_eq!(first.ruleset, SAFETY_PLAN_RULESET_VERSION);
        assert!(!first.cues.is_empty());
        assert!(first.show.impact_count > 0);
        assert_eq!(
            first.to_json_string().unwrap(),
            second.to_json_string().unwrap()
        );
        assert!(
            first
                .render_markdown()
                .contains("A qualified responsible person")
        );
    }

    #[test]
    fn missing_zones_block_the_plan() {
        let mut doc = demo();
        doc.safety_zones.clear();
        let report = plan(&doc).unwrap();
        assert_eq!(report.disposition, PlanDisposition::Blocked);
        assert!(report.findings.iter().any(|finding| finding.code == "S001"));
        assert!(report.findings.iter().any(|finding| finding.code == "S004"));
    }

    #[test]
    fn complete_separated_zones_are_ready_only_for_human_review() {
        let mut doc = demo();
        doc.safety_zones = vec![
            zone(
                201,
                SafetyZoneKind::Fallout,
                rectangle(-1_000_000, 1_000_000, -1_000_000, 1_000_000),
            ),
            zone(
                202,
                SafetyZoneKind::Exclusion,
                rectangle(-1_000_000, 1_000_000, -1_000_000, 1_000_000),
            ),
            zone(
                203,
                SafetyZoneKind::Firing,
                rectangle(-20_000, 20_000, -20_000, 20_000),
            ),
            zone(
                204,
                SafetyZoneKind::Audience,
                rectangle(2_000_000, 2_100_000, 2_000_000, 2_100_000),
            ),
        ];
        let report = plan(&doc).unwrap();
        assert_eq!(report.disposition, PlanDisposition::ReadyForHumanReview);
        assert!(report.findings.is_empty());
        assert!(report.render_markdown().contains("READY FOR HUMAN REVIEW"));
    }

    #[test]
    fn invalid_source_document_is_rejected() {
        let mut doc = demo();
        doc.cues[0].position_id = Id::from_uuid(pyrafx_model::Uuid::nil());
        assert!(matches!(
            plan(&doc),
            Err(SafetyPlanError::InvalidDocument { .. })
        ));
    }

    #[test]
    fn no_cue_produces_blocking_no_envelope_finding() {
        let mut doc = demo();
        doc.cues.clear();
        doc.channel_assignments.clear();
        let report = plan(&doc).unwrap();
        assert_eq!(report.disposition, PlanDisposition::Blocked);
        assert!(report.findings.iter().any(|finding| finding.code == "S009"));
    }

    #[test]
    fn invalid_assumptions_are_rejected_even_without_cues() {
        let mut doc = demo();
        doc.cues.clear();
        doc.channel_assignments.clear();
        let mut invalid = FalloutConfig::new(Millimeters::ZERO, Millimeters::ZERO);
        invalid.max_total_steps = 0;
        assert!(matches!(
            generate_safety_plan(&doc, &WindProfile::calm(), DragModel::None, invalid),
            Err(SafetyPlanError::Fallout(FalloutError::InvalidConfig { .. }))
        ));
    }

    #[test]
    fn impact_and_step_budgets_are_show_wide() {
        let doc = demo();
        let mut limited = FalloutConfig::new(Millimeters::ZERO, Millimeters::new(10_000));
        limited.max_impacts = 100;
        assert!(matches!(
            generate_safety_plan(&doc, &WindProfile::calm(), DragModel::None, limited),
            Err(SafetyPlanError::Fallout(
                FalloutError::ImpactLimitExceeded {
                    requested: 240,
                    limit: 100
                }
            ))
        ));

        limited.max_impacts = 10_000;
        limited.max_total_steps = 1;
        assert!(matches!(
            generate_safety_plan(&doc, &WindProfile::calm(), DragModel::None, limited),
            Err(SafetyPlanError::Fallout(FalloutError::StepLimitExceeded {
                limit: 1
            }))
        ));
    }

    #[test]
    fn wind_imports_remain_explicit() {
        assert_eq!(WindVelocity::CALM.east.get(), 0);
    }
}
