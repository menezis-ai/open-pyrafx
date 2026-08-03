//! Semantic validation of PyraFX v0.1 documents.
//!
//! Schema validation proves a document is *well-formed*; this crate proves it
//! is *coherent*: references resolve, channels do not collide, safety zones
//! are drawable. Rule codes are stable and documented in
//! `docs/spec/v0.1.md` § Validation rules.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use pyrafx_core::{Id, Micros};
use pyrafx_model::{DeviceKind, EffectFamily, PyraFile};
use schemars::JsonSchema;
use serde::Serialize;

/// Default minimum interval between two shell shots reusing one position's
/// tubes (rule W004). Overridable per position with `Position.reload_time`.
/// Documented in `docs/spec/v0.1.md` § Validation rules.
pub const DEFAULT_POSITION_RELOAD: Micros = Micros::from_seconds(5);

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
    check_position_reload(&mut diagnostics, doc);
    check_device_recharge(&mut diagnostics, doc);
    check_total_channel_capacity(&mut diagnostics, doc);
    check_quantity_vs_channels(&mut diagnostics, doc);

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

/// W004 — two shell shots reusing the same position within the reload
/// window. Only `shell` and `custom` effects consume a mortar tube;
/// mines, comets and fountains are single-shot articles. The window is
/// `Position.reload_time`, or [`DEFAULT_POSITION_RELOAD`] when undeclared.
fn check_position_reload(diagnostics: &mut Vec<Diagnostic>, doc: &PyraFile) {
    let families: HashMap<Id, EffectFamily> =
        doc.effects.iter().map(|e| (e.id, e.family)).collect();
    let reload: HashMap<Id, Micros> = doc
        .positions
        .iter()
        .map(|p| (p.id, p.reload_time.unwrap_or(DEFAULT_POSITION_RELOAD)))
        .collect();

    let mut shots_by_position: BTreeMap<Id, Vec<(Micros, Id, usize)>> = BTreeMap::new();
    for (i, cue) in doc.cues.iter().enumerate() {
        let Some(family) = families.get(&cue.effect_id) else {
            continue; // unknown effect: reported by E002
        };
        if !matches!(family, EffectFamily::Shell | EffectFamily::Custom) {
            continue;
        }
        if !reload.contains_key(&cue.position_id) {
            continue; // unknown position: reported by E002
        }
        shots_by_position
            .entry(cue.position_id)
            .or_default()
            .push((cue.time, cue.id, i));
    }

    for (position_id, mut shots) in shots_by_position {
        let window = reload[&position_id];
        shots.sort_by_key(|(time, id, _)| (*time, *id));
        for pair in shots.windows(2) {
            let (prev_time, prev_id, _) = pair[0];
            let (time, id, index) = pair[1];
            let delta = time.saturating_sub(prev_time);
            if delta < window {
                diagnostics.push(Diagnostic::warning(
                    "W004",
                    format!("cues[{index}]"),
                    format!(
                        "cue {id} fires from position {position_id} {} µs after cue {prev_id}, \
                         within the reload window of {} µs",
                        delta.get(),
                        window.get()
                    ),
                ));
            }
        }
    }
}

/// W005 — two shots fired by the same device within its recharge window.
/// Only devices that declare `channel_recharge` are checked (modern
/// capacitor-discharge modules fire every channel simultaneously and never
/// declare one).
fn check_device_recharge(diagnostics: &mut Vec<Diagnostic>, doc: &PyraFile) {
    let recharge: HashMap<Id, Micros> = doc
        .devices
        .iter()
        .filter_map(|d| d.channel_recharge.map(|r| (d.id, r)))
        .collect();
    if recharge.is_empty() {
        return;
    }
    let cue_time: HashMap<Id, Micros> = doc.cues.iter().map(|c| (c.id, c.time)).collect();

    let mut shots_by_device: BTreeMap<Id, Vec<(Micros, Id, usize)>> = BTreeMap::new();
    for (i, assignment) in doc.channel_assignments.iter().enumerate() {
        if !recharge.contains_key(&assignment.device_id) {
            continue;
        }
        let Some(&time) = cue_time.get(&assignment.cue_id) else {
            continue; // unknown cue: reported by E003
        };
        shots_by_device
            .entry(assignment.device_id)
            .or_default()
            .push((time, assignment.cue_id, i));
    }

    for (device_id, mut shots) in shots_by_device {
        let window = recharge[&device_id];
        shots.sort_by_key(|(time, id, _)| (*time, *id));
        for pair in shots.windows(2) {
            let (prev_time, prev_id, _) = pair[0];
            let (time, id, index) = pair[1];
            let delta = time.saturating_sub(prev_time);
            if delta < window {
                diagnostics.push(Diagnostic::warning(
                    "W005",
                    format!("channel_assignments[{index}]"),
                    format!(
                        "cue {id} fires on device {device_id} {} µs after cue {prev_id}, \
                         within the channel recharge window of {} µs",
                        delta.get(),
                        window.get()
                    ),
                ));
            }
        }
    }
}

/// W006 — the show needs more firing channels than the firing modules
/// provide (one channel per cue).
fn check_total_channel_capacity(diagnostics: &mut Vec<Diagnostic>, doc: &PyraFile) {
    let total: u64 = doc
        .devices
        .iter()
        .filter(|d| d.kind == DeviceKind::FiringModule)
        .map(|d| u64::from(d.channel_count))
        .sum();
    let needed = doc.cues.len() as u64;
    if needed > total {
        diagnostics.push(Diagnostic::warning(
            "W006",
            "cues".to_owned(),
            format!(
                "show needs {needed} firing channels (one per cue) but firing modules \
                 provide {total}"
            ),
        ));
    }
}

/// W007 — a product cue firing several articles simultaneously needs at
/// least `quantity` wired channels (one e-match per article). Series
/// wiring on a single channel exists in the field, hence a warning.
fn check_quantity_vs_channels(diagnostics: &mut Vec<Diagnostic>, doc: &PyraFile) {
    let mut channels_per_cue: HashMap<Id, u32> = HashMap::new();
    for assignment in &doc.channel_assignments {
        *channels_per_cue.entry(assignment.cue_id).or_insert(0) += 1;
    }
    for (i, cue) in doc.cues.iter().enumerate() {
        let wired = channels_per_cue.get(&cue.id).copied().unwrap_or(0);
        if cue.product_id.is_some() && wired > 0 && wired < cue.quantity {
            diagnostics.push(Diagnostic::warning(
                "W007",
                format!("cues[{i}]"),
                format!(
                    "cue {} fires {} article(s) through {} channel(s); \
                     one e-match per article expected",
                    cue.id, cue.quantity, wired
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
            reload_time: None,
            notes: None,
            extensions: Default::default(),
        });
        doc.products.push(Product {
            id: id(40),
            name: "Peony 75mm".to_owned(),
            manufacturer: None,
            caliber: None,
            effect_id: Some(id(20)),
            openpyrodb_id: None,
            unit_price_cents: None,
            currency: None,
            extensions: Default::default(),
        });
        doc.devices.push(Device {
            id: id(50),
            name: "Module 1".to_owned(),
            kind: DeviceKind::FiringModule,
            channel_count: 32,
            channel_recharge: None,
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

    #[test]
    fn close_shell_shots_same_position_trigger_w004() {
        let mut doc = base_doc();
        doc.cues.push(cue(13, 10));
        doc.cues.push(cue(14, 12));
        let report = validate(&doc);
        assert!(codes(&report).contains("W004"), "{:?}", report.diagnostics);
        assert!(report.is_valid());
    }

    #[test]
    fn distant_shell_shots_same_position_pass_w004() {
        let mut doc = base_doc();
        doc.cues.push(cue(15, 10));
        doc.cues.push(cue(16, 20));
        assert!(!codes(&validate(&doc)).contains("W004"));
    }

    #[test]
    fn position_reload_time_overrides_default_window() {
        let mut doc = base_doc();
        doc.positions[0].reload_time = Some(Micros::from_seconds(1));
        doc.cues.push(cue(17, 10));
        doc.cues.push(cue(18, 12));
        assert!(!codes(&validate(&doc)).contains("W004"));
    }

    #[test]
    fn non_shell_effects_are_ignored_by_w004() {
        let mut doc = base_doc();
        doc.effects[0].family = EffectFamily::Fountain;
        doc.cues.push(cue(19, 10));
        doc.cues.push(cue(20, 10));
        assert!(!codes(&validate(&doc)).contains("W004"));
    }

    #[test]
    fn close_shots_on_recharging_device_trigger_w005() {
        let mut doc = base_doc();
        doc.devices[0].channel_recharge = Some(Micros::from_millis(100));
        doc.cues.push(cue(21, 10));
        let mut c = cue(22, 10);
        c.time = Micros::new(10_050_000);
        doc.cues.push(c);
        for (channel, cue_id) in [(0, id(121)), (1, id(122))] {
            doc.channel_assignments.push(ChannelAssignment {
                cue_id,
                device_id: id(50),
                channel,
                extensions: Default::default(),
            });
        }
        let report = validate(&doc);
        assert!(codes(&report).contains("W005"), "{:?}", report.diagnostics);
    }

    #[test]
    fn device_without_recharge_declaration_skips_w005() {
        let mut doc = base_doc();
        doc.cues.push(cue(23, 10));
        let mut c = cue(24, 10);
        c.time = Micros::new(10_001_000);
        doc.cues.push(c);
        for (channel, cue_id) in [(0, id(123)), (1, id(124))] {
            doc.channel_assignments.push(ChannelAssignment {
                cue_id,
                device_id: id(50),
                channel,
                extensions: Default::default(),
            });
        }
        assert!(!codes(&validate(&doc)).contains("W005"));
    }

    #[test]
    fn cue_count_beyond_total_capacity_triggers_w006() {
        let mut doc = base_doc();
        for n in 0..33 {
            doc.cues.push(cue(30 + n, 5 + n as u64));
        }
        let report = validate(&doc);
        assert!(codes(&report).contains("W006"), "{:?}", report.diagnostics);
        assert!(report.is_valid());
    }

    #[test]
    fn capacity_sufficient_for_show_passes_w006() {
        let mut doc = base_doc();
        doc.cues.push(cue(25, 5));
        assert!(!codes(&validate(&doc)).contains("W006"));
    }

    #[test]
    fn product_quantity_above_wired_channels_triggers_w007() {
        let mut doc = base_doc();
        let mut c = cue(26, 5);
        c.product_id = Some(id(40));
        c.quantity = 3;
        doc.cues.push(c);
        doc.channel_assignments.push(ChannelAssignment {
            cue_id: id(126),
            device_id: id(50),
            channel: 0,
            extensions: Default::default(),
        });
        let report = validate(&doc);
        assert!(codes(&report).contains("W007"), "{:?}", report.diagnostics);
    }

    #[test]
    fn fully_wired_quantity_passes_w007() {
        let mut doc = base_doc();
        let mut c = cue(27, 5);
        c.product_id = Some(id(40));
        c.quantity = 2;
        doc.cues.push(c);
        for channel in 0..2 {
            doc.channel_assignments.push(ChannelAssignment {
                cue_id: id(127),
                device_id: id(50),
                channel,
                extensions: Default::default(),
            });
        }
        assert!(!codes(&validate(&doc)).contains("W007"));
    }
}
