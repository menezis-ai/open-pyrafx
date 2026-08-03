//! Canonical, identity-based diff between two PyraFX show documents.
//!
//! Entities are matched by their stable `Id` (channel assignments by their
//! `(device_id, channel)` pair), never by document position: reordering a
//! collection is not a change. Field-level differences are computed on the
//! canonical JSON projection of each entity, so the result is deterministic
//! and byte-stable across machines.
//!
//! The exit-code contract of `pyrafx diff` mirrors `diff(1)`: `0` when
//! identical, `1` when differences exist, `2` on I/O or parse failure.

use pyrafx_model::PyraFile;
use serde::Serialize;
use serde_json::Value;

/// One field-level difference. `None` means the field is absent on that
/// side (canonical form omits absent optional fields).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FieldChange {
    /// Dotted path inside the entity, e.g. `time` or `coordinates.x`.
    pub path: String,
    /// Value on the A side, `None` when absent.
    pub old: Option<Value>,
    /// Value on the B side, `None` when absent.
    pub new: Option<Value>,
}

/// One entity-level difference inside a collection.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EntityChange {
    /// Present only in B.
    Added {
        /// Identity of the entity (UUID string, or `device:channel`).
        key: String,
        /// Human hint: entity name, or `@<time> µs` for cues.
        label: Option<String>,
        /// Deterministic sort hint (e.g. firing time for cues).
        #[serde(skip)]
        sort_key: String,
    },
    /// Present only in A.
    Removed {
        /// Identity of the entity.
        key: String,
        /// Human hint.
        label: Option<String>,
        /// Deterministic sort hint.
        #[serde(skip)]
        sort_key: String,
    },
    /// Present in both, with field-level differences.
    Changed {
        /// Identity of the entity.
        key: String,
        /// Human hint.
        label: Option<String>,
        /// Field-level differences.
        fields: Vec<FieldChange>,
        /// Deterministic sort hint.
        #[serde(skip)]
        sort_key: String,
    },
}

impl EntityChange {
    fn sort_key(&self) -> &str {
        match self {
            Self::Added { sort_key, .. }
            | Self::Removed { sort_key, .. }
            | Self::Changed { sort_key, .. } => sort_key,
        }
    }
}

/// Differences inside one root collection (`cues`, `effects`, …).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CollectionDiff {
    /// Root field name of the collection.
    pub name: &'static str,
    /// Entity-level differences, in deterministic order.
    pub changes: Vec<EntityChange>,
}

/// The complete diff between two documents.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ShowDiff {
    /// Differences on root-level fields (`format_version`, root extensions).
    pub root: Vec<FieldChange>,
    /// Differences inside the `show` block (paths prefixed with `show.`).
    pub show: Vec<FieldChange>,
    /// Differences per collection, in document order.
    pub collections: Vec<CollectionDiff>,
}

impl ShowDiff {
    /// `true` when both documents are semantically identical.
    pub fn is_identical(&self) -> bool {
        self.root.is_empty()
            && self.show.is_empty()
            && self.collections.iter().all(|c| c.changes.is_empty())
    }

    /// `(added, removed, changed)` entity counts across all collections.
    pub fn counts(&self) -> (usize, usize, usize) {
        let mut counts = (0, 0, 0);
        for collection in &self.collections {
            for change in &collection.changes {
                match change {
                    EntityChange::Added { .. } => counts.0 += 1,
                    EntityChange::Removed { .. } => counts.1 += 1,
                    EntityChange::Changed { .. } => counts.2 += 1,
                }
            }
        }
        counts
    }
}

/// Identity + deterministic sort hint + canonical projection of one entity.
struct Entry {
    id: String,
    sort: String,
    value: Value,
}

/// Computes the semantic diff between documents `a` and `b`.
pub fn diff_documents(a: &PyraFile, b: &PyraFile) -> ShowDiff {
    let mut diff = ShowDiff::default();

    diff_root(&mut diff, a, b);
    diff_show(&mut diff, a, b);

    let by_id = |value: &Value| value["id"].as_str().unwrap_or_default().to_owned();
    let cue_sort = |value: &Value| {
        format!(
            "{:020}:{}",
            value["time"].as_u64().unwrap_or_default(),
            value["id"].as_str().unwrap_or_default()
        )
    };

    diff.collections.push(collect(
        "tracks",
        entries(&a.tracks, &by_id, &by_id),
        entries(&b.tracks, &by_id, &by_id),
    ));
    diff.collections.push(collect(
        "cues",
        entries(&a.cues, &by_id, &cue_sort),
        entries(&b.cues, &by_id, &cue_sort),
    ));
    diff.collections.push(collect(
        "effects",
        entries(&a.effects, &by_id, &by_id),
        entries(&b.effects, &by_id, &by_id),
    ));
    diff.collections.push(collect(
        "products",
        entries(&a.products, &by_id, &by_id),
        entries(&b.products, &by_id, &by_id),
    ));
    diff.collections.push(collect(
        "positions",
        entries(&a.positions, &by_id, &by_id),
        entries(&b.positions, &by_id, &by_id),
    ));
    diff.collections.push(collect(
        "devices",
        entries(&a.devices, &by_id, &by_id),
        entries(&b.devices, &by_id, &by_id),
    ));

    let assignment_key = |value: &Value| {
        format!(
            "{}:{:010}",
            value["device_id"].as_str().unwrap_or_default(),
            value["channel"].as_u64().unwrap_or_default()
        )
    };
    diff.collections.push(collect(
        "channel_assignments",
        entries(&a.channel_assignments, &assignment_key, &assignment_key),
        entries(&b.channel_assignments, &assignment_key, &assignment_key),
    ));

    diff.collections.push(collect(
        "safety_zones",
        entries(&a.safety_zones, &by_id, &by_id),
        entries(&b.safety_zones, &by_id, &by_id),
    ));
    diff.collections.push(collect(
        "assets",
        entries(&a.assets, &by_id, &by_id),
        entries(&b.assets, &by_id, &by_id),
    ));

    for collection in &mut diff.collections {
        collection
            .changes
            .sort_by(|x, y| x.sort_key().cmp(y.sort_key()));
    }
    diff
}

/// Projects entities to their diff entries.
fn entries<T: Serialize>(
    items: &[T],
    id: &dyn Fn(&Value) -> String,
    sort: &dyn Fn(&Value) -> String,
) -> Vec<Entry> {
    items
        .iter()
        .map(|item| {
            let value = serde_json::to_value(item).expect("entities serialize");
            Entry {
                id: id(&value),
                sort: sort(&value),
                value,
            }
        })
        .collect()
}

/// Diffs two same-collection entry lists, matched on identity.
fn collect(name: &'static str, a: Vec<Entry>, b: Vec<Entry>) -> CollectionDiff {
    let mut changes = Vec::new();
    let b_map: std::collections::BTreeMap<&str, &Entry> =
        b.iter().map(|e| (e.id.as_str(), e)).collect();
    let a_ids: std::collections::BTreeSet<&str> = a.iter().map(|e| e.id.as_str()).collect();

    for entry_a in &a {
        match b_map.get(entry_a.id.as_str()) {
            None => changes.push(EntityChange::Removed {
                key: entry_a.id.clone(),
                label: label(&entry_a.value),
                sort_key: entry_a.sort.clone(),
            }),
            Some(entry_b) => {
                let mut fields = Vec::new();
                diff_value("", &entry_a.value, &entry_b.value, &mut fields);
                if !fields.is_empty() {
                    changes.push(EntityChange::Changed {
                        key: entry_a.id.clone(),
                        label: label(&entry_b.value),
                        fields,
                        sort_key: entry_a.sort.clone(),
                    });
                }
            }
        }
    }
    for entry_b in &b {
        if !a_ids.contains(entry_b.id.as_str()) {
            changes.push(EntityChange::Added {
                key: entry_b.id.clone(),
                label: label(&entry_b.value),
                sort_key: entry_b.sort.clone(),
            });
        }
    }
    CollectionDiff { name, changes }
}

/// Human hint for an entity: its `name`, else `@<time> µs`, else nothing.
fn label(value: &Value) -> Option<String> {
    if let Some(name) = value.get("name").and_then(Value::as_str) {
        return Some(name.to_owned());
    }
    value
        .get("time")
        .and_then(Value::as_u64)
        .map(|time| format!("@ {time} µs"))
}

/// Diffs root-level fields: `format_version` and foreign extensions.
fn diff_root(diff: &mut ShowDiff, a: &PyraFile, b: &PyraFile) {
    if a.format_version != b.format_version {
        diff.root.push(FieldChange {
            path: "format_version".to_owned(),
            old: Some(Value::from(a.format_version.as_str())),
            new: Some(Value::from(b.format_version.as_str())),
        });
    }
    let ext_a = serde_json::to_value(&a.extensions).expect("extensions serialize");
    let ext_b = serde_json::to_value(&b.extensions).expect("extensions serialize");
    diff_value("extensions", &ext_a, &ext_b, &mut diff.root);
}

/// Diffs the `show` metadata block.
fn diff_show(diff: &mut ShowDiff, a: &PyraFile, b: &PyraFile) {
    let show_a = serde_json::to_value(&a.show).expect("show serializes");
    let show_b = serde_json::to_value(&b.show).expect("show serializes");
    diff_value("show", &show_a, &show_b, &mut diff.show);
}

/// Recursive field-level comparison. Objects are compared key by key,
/// arrays index by index; anything else is a leaf change.
fn diff_value(path: &str, a: &Value, b: &Value, out: &mut Vec<FieldChange>) {
    match (a, b) {
        (Value::Object(map_a), Value::Object(map_b)) => {
            let mut keys: Vec<&str> = map_a
                .keys()
                .chain(map_b.keys())
                .map(String::as_str)
                .collect();
            keys.sort_unstable();
            keys.dedup();
            for key in keys {
                let child_path = if path.is_empty() {
                    key.to_owned()
                } else {
                    format!("{path}.{key}")
                };
                match (map_a.get(key), map_b.get(key)) {
                    (Some(child_a), Some(child_b)) => {
                        diff_value(&child_path, child_a, child_b, out);
                    }
                    (Some(child_a), None) => out.push(FieldChange {
                        path: child_path,
                        old: Some(child_a.clone()),
                        new: None,
                    }),
                    (None, Some(child_b)) => out.push(FieldChange {
                        path: child_path,
                        old: None,
                        new: Some(child_b.clone()),
                    }),
                    (None, None) => unreachable!("key from union is present somewhere"),
                }
            }
        }
        (Value::Array(items_a), Value::Array(items_b)) => {
            for index in 0..items_a.len().max(items_b.len()) {
                let child_path = format!("{path}[{index}]");
                match (items_a.get(index), items_b.get(index)) {
                    (Some(child_a), Some(child_b)) => {
                        diff_value(&child_path, child_a, child_b, out);
                    }
                    (Some(child_a), None) => out.push(FieldChange {
                        path: child_path,
                        old: Some(child_a.clone()),
                        new: None,
                    }),
                    (None, Some(child_b)) => out.push(FieldChange {
                        path: child_path,
                        old: None,
                        new: Some(child_b.clone()),
                    }),
                    (None, None) => unreachable!("index below max length"),
                }
            }
        }
        _ => {
            if a != b {
                out.push(FieldChange {
                    path: path.to_owned(),
                    old: Some(a.clone()),
                    new: Some(b.clone()),
                });
            }
        }
    }
}

/// Renders a diff for humans, one block per changed collection.
pub fn render_human(diff: &ShowDiff) -> String {
    let mut out = String::new();
    if diff.is_identical() {
        return "no differences\n".to_owned();
    }
    if !diff.root.is_empty() || !diff.show.is_empty() {
        out.push_str("document:\n");
        for change in diff.root.iter().chain(diff.show.iter()) {
            render_field(&mut out, change);
        }
    }
    let (added, removed, changed) = diff.counts();
    for collection in &diff.collections {
        if collection.changes.is_empty() {
            continue;
        }
        out.push_str(&format!("{}:\n", collection.name));
        for change in &collection.changes {
            match change {
                EntityChange::Added { key, label, .. } => {
                    render_entity_line(&mut out, "+", key, label);
                }
                EntityChange::Removed { key, label, .. } => {
                    render_entity_line(&mut out, "-", key, label);
                }
                EntityChange::Changed {
                    key, label, fields, ..
                } => {
                    render_entity_line(&mut out, "~", key, label);
                    for field in fields {
                        render_field(&mut out, field);
                    }
                }
            }
        }
    }
    out.push_str(&format!(
        "{added} added, {removed} removed, {changed} changed\n"
    ));
    out
}

fn render_entity_line(out: &mut String, marker: &str, key: &str, label: &Option<String>) {
    match label {
        Some(text) => out.push_str(&format!("  {marker} {key} \"{text}\"\n")),
        None => out.push_str(&format!("  {marker} {key}\n")),
    }
}

fn render_field(out: &mut String, change: &FieldChange) {
    out.push_str(&format!(
        "    {}: {} → {}\n",
        change.path,
        render_value(&change.old),
        render_value(&change.new)
    ));
}

/// Compact, deterministic rendering of one side of a field change.
fn render_value(value: &Option<Value>) -> String {
    match value {
        None => "<absent>".to_owned(),
        Some(Value::String(text)) => format!("\"{text}\""),
        Some(other) => {
            let compact = serde_json::to_string(other).expect("value serializes");
            if compact.chars().count() > 48 {
                let truncated: String = compact.chars().take(45).collect();
                format!("{truncated}…")
            } else {
                compact
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pyrafx_core::{Id, Micros, Uuid};
    use pyrafx_model::{
        ChannelAssignment, Cue, Device, DeviceKind, EffectDef, EffectFamily, Point3, Position,
        Show, Track, TrackKind,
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

    fn collection<'a>(diff: &'a ShowDiff, name: &str) -> &'a CollectionDiff {
        diff.collections
            .iter()
            .find(|c| c.name == name)
            .expect("collection exists")
    }

    #[test]
    fn identical_documents_have_empty_diff() {
        let doc = base_doc();
        let diff = diff_documents(&doc, &doc);
        assert!(diff.is_identical());
        assert_eq!(render_human(&diff), "no differences\n");
    }

    #[test]
    fn reordering_a_collection_is_not_a_change() {
        let mut a = base_doc();
        a.cues.push(cue(1, 5));
        a.cues.push(cue(2, 10));
        let mut b = a.clone();
        b.cues.reverse();
        let diff = diff_documents(&a, &b);
        assert!(diff.is_identical(), "{diff:?}");
    }

    #[test]
    fn added_removed_changed_cues_are_classified() {
        let mut a = base_doc();
        a.cues.push(cue(1, 5)); // stays
        a.cues.push(cue(2, 10)); // removed in b
        a.cues.push(cue(3, 15)); // changed in b

        let mut b = base_doc();
        b.cues.push(cue(1, 5));
        let mut moved = cue(3, 20);
        moved.notes = Some("finale".to_owned());
        b.cues.push(moved);
        b.cues.push(cue(4, 25)); // added in b

        let diff = diff_documents(&a, &b);
        assert!(!diff.is_identical());
        assert_eq!(diff.counts(), (1, 1, 1));

        let cues = collection(&diff, "cues");
        let changed = cues
            .changes
            .iter()
            .find_map(|c| match c {
                EntityChange::Changed { fields, .. } => Some(fields),
                _ => None,
            })
            .expect("one changed cue");
        let paths: Vec<&str> = changed.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, ["notes", "time"]);
        assert_eq!(changed[1].old, Some(Value::from(15_000_000u64)));
        assert_eq!(changed[1].new, Some(Value::from(20_000_000u64)));
    }

    #[test]
    fn show_and_root_fields_are_diffed() {
        let mut a = base_doc();
        let mut b = base_doc();
        b.show.name = "Renamed".to_owned();
        b.show.duration = Micros::from_seconds(90);
        b.extensions.insert("x_vendor".to_owned(), Value::from(3));
        a.format_version = "0.0".to_owned();

        let diff = diff_documents(&a, &b);
        assert_eq!(diff.root.len(), 2);
        assert_eq!(diff.root[0].path, "format_version");
        assert_eq!(diff.root[1].path, "extensions.x_vendor");
        let show_paths: Vec<&str> = diff.show.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(show_paths, ["show.duration", "show.name"]);
    }

    #[test]
    fn channel_assignments_match_on_device_and_channel() {
        let mut a = base_doc();
        a.cues.push(cue(1, 5));
        a.cues.push(cue(2, 10));
        a.channel_assignments.push(ChannelAssignment {
            cue_id: id(101),
            device_id: id(50),
            channel: 0,
            extensions: Default::default(),
        });
        let mut b = a.clone();
        b.channel_assignments.clear();
        b.channel_assignments.push(ChannelAssignment {
            cue_id: id(102),
            device_id: id(50),
            channel: 0,
            extensions: Default::default(),
        });

        let diff = diff_documents(&a, &b);
        let assignments = collection(&diff, "channel_assignments");
        let changed: Vec<_> = assignments
            .changes
            .iter()
            .filter(|c| matches!(c, EntityChange::Changed { .. }))
            .collect();
        assert_eq!(changed.len(), 1, "{assignments:?}");
    }

    #[test]
    fn nested_field_paths_are_dotted() {
        let a = base_doc();
        let mut b = base_doc();
        b.positions[0].coordinates.x = 5_000.into();
        let diff = diff_documents(&a, &b);
        let positions = collection(&diff, "positions");
        match &positions.changes[0] {
            EntityChange::Changed { fields, .. } => {
                assert_eq!(fields[0].path, "coordinates.x");
            }
            other => panic!("expected change, got {other:?}"),
        }
    }

    #[test]
    fn human_render_lists_changes_and_counts() {
        let mut a = base_doc();
        a.cues.push(cue(1, 5));
        let b = base_doc();
        let diff = diff_documents(&a, &b);
        let text = render_human(&diff);
        assert!(text.contains("cues:"), "{text}");
        assert!(text.contains("- "), "{text}");
        assert!(text.contains("@ 5000000 µs"), "{text}");
        assert!(text.contains("0 added, 1 removed, 0 changed"), "{text}");
    }

    #[test]
    fn render_is_deterministic() {
        let mut a = base_doc();
        a.cues.push(cue(1, 5));
        let mut b = base_doc();
        b.cues.push(cue(2, 7));
        let first = render_human(&diff_documents(&a, &b));
        let second = render_human(&diff_documents(&a, &b));
        assert_eq!(first, second);
    }

    #[test]
    fn json_projection_is_machine_readable() {
        let mut a = base_doc();
        a.cues.push(cue(1, 5));
        let b = base_doc();
        let diff = diff_documents(&a, &b);
        let json = serde_json::to_value(&diff).expect("diff serializes");
        assert_eq!(json["collections"][1]["name"], "cues");
        assert_eq!(json["collections"][1]["changes"][0]["kind"], "removed");
    }
}
