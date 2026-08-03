//! Semantic validation of PyraFX v0.1 documents.
//!
//! Schema validation proves a document is *well-formed*; this crate proves it
//! is *coherent*: references resolve, channels do not collide, safety zones
//! are drawable. Rule codes are stable and documented in
//! `docs/spec/v0.1.md` § Validation rules.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use pyrafx_core::Id;
use pyrafx_model::PyraFile;
use schemars::JsonSchema;
use serde::Serialize;

/// Severity of a [`Diagnostic`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    /// Blocks the document from being considered valid.
    Error,
    /// Suspicious, but the document can still be used.
    Warning,
}

impl Severity {
    /// `true` for [`Severity::Error`].
    pub const fn is_error(self) -> bool {
        matches!(self, Self::Error)
    }
}

/// A single validation finding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Diagnostic {
    /// Severity of the finding.
    pub severity: Severity,
    /// Stable rule code, e.g. `E005`.
    pub code: &'static str,
    /// Human-readable explanation.
    pub message: String,
    /// JSON-ish path of the offending entity, e.g. `cues[3]`.
    pub path: String,
}

impl Diagnostic {
    fn error(code: &'static str, path: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            severity: Severity::Error,
            code,
            message: message.into(),
            path: path.into(),
        }
    }

    fn warning(code: &'static str, path: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            severity: Severity::Warning,
            code,
            message: message.into(),
            path: path.into(),
        }
    }
}

/// Result of validating a document.
#[derive(Debug, Clone, Default, Serialize)]
pub struct ValidationReport {
    /// All findings, in stable document order.
    pub diagnostics: Vec<Diagnostic>,
}

impl ValidationReport {
    /// Number of error-severity findings.
    pub fn error_count(&self) -> usize {
        self.diagnostics
            .iter()
            .filter(|d| d.severity.is_error())
            .count()
    }

    /// Number of warning-severity findings.
    pub fn warning_count(&self) -> usize {
        self.diagnostics.len() - self.error_count()
    }

    /// `true` when the document has no error-severity finding.
    pub fn is_valid(&self) -> bool {
        self.error_count() == 0
    }
}

/// Validates a document against every v0.1 semantic rule.
pub fn validate(doc: &PyraFile) -> ValidationReport {
    let mut diagnostics = Vec::new();

    let mut ids: HashMap<Id, &'static str> = HashMap::new();
    collect_ids(&mut diagnostics, &mut ids, doc);

    check_cue_references(&mut diagnostics, doc);
    check_channel_assignments(&mut diagnostics, doc);
    check_safety_zones(&mut diagnostics, doc);
    check_time_ordering(&mut diagnostics, doc);
    check_show_duration(&mut diagnostics, doc);
    check_unassigned_products(&mut diagnostics, doc);

    ValidationReport { diagnostics }
}

/// E001 — identifiers must be unique across the whole document.
fn collect_ids(
    diagnostics: &mut Vec<Diagnostic>,
    ids: &mut HashMap<Id, &'static str>,
    doc: &PyraFile,
) {
    let mut insert =
        |diagnostics: &mut Vec<Diagnostic>, id: Id, kind: &'static str, path: String| {
            if let Some(previous) = ids.insert(id, kind) {
                diagnostics.push(Diagnostic::error(
                    "E001",
                    path,
                    format!("duplicate id {id} (already used by a {previous})"),
                ));
            }
        };

    insert(diagnostics, doc.show.id, "show", "show".to_owned());
    for (i, t) in doc.tracks.iter().enumerate() {
        insert(diagnostics, t.id, "track", format!("tracks[{i}]"));
    }
    for (i, c) in doc.cues.iter().enumerate() {
        insert(diagnostics, c.id, "cue", format!("cues[{i}]"));
    }
    for (i, e) in doc.effects.iter().enumerate() {
        insert(diagnostics, e.id, "effect", format!("effects[{i}]"));
    }
    for (i, p) in doc.products.iter().enumerate() {
        insert(diagnostics, p.id, "product", format!("products[{i}]"));
    }
    for (i, p) in doc.positions.iter().enumerate() {
        insert(diagnostics, p.id, "position", format!("positions[{i}]"));
    }
    for (i, d) in doc.devices.iter().enumerate() {
        insert(diagnostics, d.id, "device", format!("devices[{i}]"));
    }
    for (i, z) in doc.safety_zones.iter().enumerate() {
        insert(
            diagnostics,
            z.id,
            "safety_zone",
            format!("safety_zones[{i}]"),
        );
    }
    for (i, a) in doc.assets.iter().enumerate() {
        insert(diagnostics, a.id, "asset", format!("assets[{i}]"));
    }
}

/// E002 — every reference carried by a cue must resolve.
fn check_cue_references(diagnostics: &mut Vec<Diagnostic>, doc: &PyraFile) {
    let tracks: BTreeSet<Id> = doc.tracks.iter().map(|t| t.id).collect();
    let effects: BTreeSet<Id> = doc.effects.iter().map(|e| e.id).collect();
    let positions: BTreeSet<Id> = doc.positions.iter().map(|p| p.id).collect();
    let products: BTreeSet<Id> = doc.products.iter().map(|p| p.id).collect();

    for (i, cue) in doc.cues.iter().enumerate() {
        let path = format!("cues[{i}]");
        if !tracks.contains(&cue.track_id) {
            diagnostics.push(Diagnostic::error(
                "E002",
                path.clone(),
                format!("cue {} references unknown track {}", cue.id, cue.track_id),
            ));
        }
        if !effects.contains(&cue.effect_id) {
            diagnostics.push(Diagnostic::error(
                "E002",
                path.clone(),
                format!("cue {} references unknown effect {}", cue.id, cue.effect_id),
            ));
        }
        if !positions.contains(&cue.position_id) {
            diagnostics.push(Diagnostic::error(
                "E002",
                path.clone(),
                format!(
                    "cue {} references unknown position {}",
                    cue.id, cue.position_id
                ),
            ));
        }
        if let Some(product_id) = cue.product_id
            && !products.contains(&product_id)
        {
            diagnostics.push(Diagnostic::error(
                "E002",
                path.clone(),
                format!("cue {} references unknown product {}", cue.id, product_id),
            ));
        }
        if cue.quantity == 0 {
            diagnostics.push(Diagnostic::error(
                "E007",
                path,
                format!("cue {} has zero quantity", cue.id),
            ));
        }
    }
}

/// E003 / E004 / E005 — channel assignments must resolve, stay in range and
/// not collide.
fn check_channel_assignments(diagnostics: &mut Vec<Diagnostic>, doc: &PyraFile) {
    let cues: BTreeSet<Id> = doc.cues.iter().map(|c| c.id).collect();
    let devices: HashMap<Id, u32> = doc
        .devices
        .iter()
        .map(|d| (d.id, d.channel_count))
        .collect();
    let mut seen: BTreeMap<(Id, u32), Id> = BTreeMap::new();

    for (i, assignment) in doc.channel_assignments.iter().enumerate() {
        let path = format!("channel_assignments[{i}]");
        if !cues.contains(&assignment.cue_id) {
            diagnostics.push(Diagnostic::error(
                "E003",
                path.clone(),
                format!("assignment references unknown cue {}", assignment.cue_id),
            ));
        }
        match devices.get(&assignment.device_id) {
            None => diagnostics.push(Diagnostic::error(
                "E003",
                path.clone(),
                format!(
                    "assignment references unknown device {}",
                    assignment.device_id
                ),
            )),
            Some(&channel_count) if assignment.channel >= channel_count => {
                diagnostics.push(Diagnostic::error(
                    "E004",
                    path.clone(),
                    format!(
                        "channel {} out of range for device {} ({} channels)",
                        assignment.channel, assignment.device_id, channel_count
                    ),
                ));
            }
            Some(_) => {}
        }
        if let Some(previous_cue) = seen.insert(
            (assignment.device_id, assignment.channel),
            assignment.cue_id,
        ) && previous_cue != assignment.cue_id
        {
            diagnostics.push(Diagnostic::error(
                "E005",
                path,
                format!(
                    "channel {} of device {} assigned to both cue {} and cue {}",
                    assignment.channel, assignment.device_id, previous_cue, assignment.cue_id
                ),
            ));
        }
    }
}

/// E006 — a safety zone polygon needs at least 3 vertices.
fn check_safety_zones(diagnostics: &mut Vec<Diagnostic>, doc: &PyraFile) {
    for (i, zone) in doc.safety_zones.iter().enumerate() {
        if zone.polygon.len() < 3 {
            diagnostics.push(Diagnostic::error(
                "E006",
                format!("safety_zones[{i}]"),
                format!(
                    "safety zone {} has {} vertices, at least 3 required",
                    zone.id,
                    zone.polygon.len()
                ),
            ));
        }
    }
}

/// W001 — cues should be time-ordered within each track.
fn check_time_ordering(diagnostics: &mut Vec<Diagnostic>, doc: &PyraFile) {
    let mut last_time_by_track: HashMap<Id, pyrafx_core::Micros> = HashMap::new();
    for (i, cue) in doc.cues.iter().enumerate() {
        if let Some(last) = last_time_by_track.get(&cue.track_id)
            && cue.time < *last
        {
            diagnostics.push(Diagnostic::warning(
                "W001",
                format!("cues[{i}]"),
                format!(
                    "cue {} ({} µs) fires before the previous cue of its track ({} µs)",
                    cue.id,
                    cue.time.get(),
                    last.get()
                ),
            ));
        }
        last_time_by_track
            .entry(cue.track_id)
            .and_modify(|last| {
                if cue.time > *last {
                    *last = cue.time;
                }
            })
            .or_insert(cue.time);
    }
}

/// W002 — the show duration should cover every cue.
fn check_show_duration(diagnostics: &mut Vec<Diagnostic>, doc: &PyraFile) {
    if let Some(last) = doc.cues.iter().map(|c| c.time).max()
        && last > doc.show.duration
    {
        diagnostics.push(Diagnostic::warning(
            "W002",
            "show".to_owned(),
            format!(
                "last cue fires at {} µs but show duration is {} µs",
                last.get(),
                doc.show.duration.get()
            ),
        ));
    }
}

/// W003 — a cue bound to a product should have a channel assignment.
fn check_unassigned_products(diagnostics: &mut Vec<Diagnostic>, doc: &PyraFile) {
    let assigned: BTreeSet<Id> = doc.channel_assignments.iter().map(|a| a.cue_id).collect();
    for (i, cue) in doc.cues.iter().enumerate() {
        if cue.product_id.is_some() && !assigned.contains(&cue.id) {
            diagnostics.push(Diagnostic::warning(
                "W003",
                format!("cues[{i}]"),
                format!(
                    "cue {} fires a product but has no channel assignment",
                    cue.id
                ),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pyrafx_core::{Micros, Uuid};
    use pyrafx_model::{
        ChannelAssignment, Cue, Device, DeviceKind, EffectDef, EffectFamily, Point2, Point3,
        Position, Product, SafetyZone, SafetyZoneKind, Show, Track, TrackKind,
    };

    fn id(n: u128) -> Id {
        Id::from_uuid(Uuid::from_u128(n))
    }

    fn base_doc() -> PyraFile {
        let show = Show {
            id: id(1),
            name: "Test show".to_owned(),
            author: None,
            description: None,
            created_with: None,
            duration: Micros::from_seconds(60),
            extensions: Default::default(),
        };
        let mut doc = PyraFile::new(show);
        doc.tracks.push(Track {
            id: id(10),
            name: "Main".to_owned(),
            kind: TrackKind::Cue,
            asset_id: None,
            extensions: Default::default(),
        });
        doc.effects.push(EffectDef {
            id: id(20),
            name: "Red peony".to_owned(),
            family: EffectFamily::Shell,
            seed: 42,
            components: Vec::new(),
            mass: None,
            extensions: Default::default(),
        });
        doc.positions.push(Position {
            id: id(30),
            name: "Front A".to_owned(),
            coordinates: Point3 {
                x: 0.into(),
                y: 0.into(),
                z: 0.into(),
            },
            notes: None,
            extensions: Default::default(),
        });
        doc.products.push(Product {
            id: id(40),
            name: "Peony 75mm".to_owned(),
            manufacturer: None,
            caliber: None,
            effect_id: Some(id(20)),
            unit_price_cents: None,
            currency: None,
            extensions: Default::default(),
        });
        doc.devices.push(Device {
            id: id(50),
            name: "Module 1".to_owned(),
            kind: DeviceKind::FiringModule,
            channel_count: 32,
            protocol_hint: None,
            extensions: Default::default(),
        });
        doc
    }

    fn cue(n: u128, time_s: u64) -> Cue {
        Cue {
            id: id(100 + n),
            track_id: id(10),
            effect_id: id(20),
            position_id: id(30),
            product_id: None,
            time: Micros::from_seconds(time_s),
            quantity: 1,
            tilt: Default::default(),
            azimuth: Default::default(),
            notes: None,
            extensions: Default::default(),
        }
    }

    fn codes(report: &ValidationReport) -> BTreeSet<&'static str> {
        report.diagnostics.iter().map(|d| d.code).collect()
    }

    #[test]
    fn valid_document_has_no_diagnostic() {
        let mut doc = base_doc();
        doc.cues.push(cue(1, 5));
        doc.channel_assignments.push(ChannelAssignment {
            cue_id: id(101),
            device_id: id(50),
            channel: 0,
            extensions: Default::default(),
        });
        let report = validate(&doc);
        assert!(report.is_valid(), "{:?}", report.diagnostics);
        assert_eq!(report.warning_count(), 0);
    }

    #[test]
    fn duplicate_ids_trigger_e001() {
        let mut doc = base_doc();
        doc.tracks.push(Track {
            id: id(10),
            name: "Clone".to_owned(),
            kind: TrackKind::Marker,
            asset_id: None,
            extensions: Default::default(),
        });
        let report = validate(&doc);
        assert!(codes(&report).contains("E001"));
        assert!(!report.is_valid());
    }

    #[test]
    fn unknown_references_trigger_e002() {
        let mut doc = base_doc();
        let mut c = cue(2, 5);
        c.track_id = id(999);
        c.position_id = id(998);
        c.effect_id = id(997);
        c.product_id = Some(id(996));
        doc.cues.push(c);
        let report = validate(&doc);
        let e002 = report
            .diagnostics
            .iter()
            .filter(|d| d.code == "E002")
            .count();
        assert_eq!(e002, 4, "{:?}", report.diagnostics);
    }

    #[test]
    fn zero_quantity_triggers_e007() {
        let mut doc = base_doc();
        let mut c = cue(3, 5);
        c.quantity = 0;
        doc.cues.push(c);
        assert!(codes(&validate(&doc)).contains("E007"));
    }

    #[test]
    fn unknown_assignment_refs_trigger_e003() {
        let mut doc = base_doc();
        doc.cues.push(cue(4, 5));
        doc.channel_assignments.push(ChannelAssignment {
            cue_id: id(104),
            device_id: id(999),
            channel: 0,
            extensions: Default::default(),
        });
        assert!(codes(&validate(&doc)).contains("E003"));
    }

    #[test]
    fn out_of_range_channel_triggers_e004() {
        let mut doc = base_doc();
        doc.cues.push(cue(5, 5));
        doc.channel_assignments.push(ChannelAssignment {
            cue_id: id(105),
            device_id: id(50),
            channel: 32,
            extensions: Default::default(),
        });
        assert!(codes(&validate(&doc)).contains("E004"));
    }

    #[test]
    fn channel_collision_triggers_e005() {
        let mut doc = base_doc();
        doc.cues.push(cue(6, 5));
        doc.cues.push(cue(7, 6));
        for cue_id in [id(106), id(107)] {
            doc.channel_assignments.push(ChannelAssignment {
                cue_id,
                device_id: id(50),
                channel: 3,
                extensions: Default::default(),
            });
        }
        assert!(codes(&validate(&doc)).contains("E005"));
    }

    #[test]
    fn degenerate_polygon_triggers_e006() {
        let mut doc = base_doc();
        doc.safety_zones.push(SafetyZone {
            id: id(60),
            kind: SafetyZoneKind::Fallout,
            polygon: vec![
                Point2 {
                    x: 0.into(),
                    y: 0.into(),
                },
                Point2 {
                    x: 1.into(),
                    y: 1.into(),
                },
            ],
            extensions: Default::default(),
        });
        assert!(codes(&validate(&doc)).contains("E006"));
    }

    #[test]
    fn out_of_order_cues_trigger_w001() {
        let mut doc = base_doc();
        doc.cues.push(cue(8, 10));
        doc.cues.push(cue(9, 5));
        let report = validate(&doc);
        assert!(codes(&report).contains("W001"));
        assert!(report.is_valid());
        assert_eq!(report.warning_count(), 1);
    }

    #[test]
    fn cue_beyond_duration_triggers_w002() {
        let mut doc = base_doc();
        doc.cues.push(cue(10, 120));
        assert!(codes(&validate(&doc)).contains("W002"));
    }

    #[test]
    fn product_cue_without_assignment_triggers_w003() {
        let mut doc = base_doc();
        let mut c = cue(11, 5);
        c.product_id = Some(id(40));
        doc.cues.push(c);
        assert!(codes(&validate(&doc)).contains("W003"));
    }

    #[test]
    fn severity_predicates() {
        assert!(Severity::Error.is_error());
        assert!(!Severity::Warning.is_error());
    }

    #[test]
    fn report_counts() {
        let mut doc = base_doc();
        let mut c = cue(12, 5);
        c.quantity = 0;
        c.product_id = Some(id(40));
        doc.cues.push(c);
        let report = validate(&doc);
        assert_eq!(report.error_count(), 1);
        assert_eq!(report.warning_count(), 1);
        assert!(!report.is_valid());
    }
}
