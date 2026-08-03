//! Vendor-neutral exporters for PyraFX shows.
//!
//! The format itself never carries vendor dialects (see
//! `docs/spec/v0.1.md` §1.5); they live here, behind the [`Exporter`]
//! trait. `generic-csv` is the reference dialect: a flat, deterministic
//! firing table any console importer or spreadsheet can consume. The full
//! column contract is documented in `docs/export-formats.md`.

use std::collections::BTreeMap;

use pyrafx_core::Id;
use pyrafx_model::PyraFile;
use thiserror::Error;

/// Failure of an export run.
#[derive(Debug, Error)]
pub enum ExportError {
    /// The document lacks data the dialect requires.
    #[error("export requires {0}, which the document does not provide")]
    MissingData(String),
}

/// A named export dialect.
pub trait Exporter {
    /// Stable dialect name as used on the CLI, e.g. `"generic-csv"`.
    fn name(&self) -> &'static str;
    /// Renders the document in the dialect. Output must be byte-deterministic.
    fn export(&self, doc: &PyraFile) -> Result<String, ExportError>;
}

/// Returns the exporter for a dialect name, if it exists.
pub fn exporter_by_name(name: &str) -> Option<Box<dyn Exporter>> {
    match name {
        "generic-csv" => Some(Box::new(GenericCsv)),
        _ => None,
    }
}

/// Names of every dialect known to this build, for error messages.
pub fn available_dialects() -> Vec<&'static str> {
    vec!["generic-csv"]
}

/// The reference CSV dialect (`docs/export-formats.md`).
///
/// Contract: UTF-8 without BOM, LF line endings, one header row, one row
/// per `(cue, wired channel)` pair — a cue wired to several channels fires
/// from several lines, a cue without assignment gets one row with empty
/// `device`/`channel`. Rows are sorted by `(time_us, position, cue id,
/// channel)`; `index` is assigned after sorting. Unresolvable references
/// render as empty cells (validation is `pyrafx validate`'s job, not the
/// exporter's).
pub struct GenericCsv;

/// Header of the reference dialect, also asserted by the golden test.
pub const GENERIC_CSV_HEADER: &str = "index,time_us,position,effect,product,caliber_mm,quantity,device,channel,tilt_mdeg,azimuth_mdeg,notes";

impl Exporter for GenericCsv {
    fn name(&self) -> &'static str {
        "generic-csv"
    }

    fn export(&self, doc: &PyraFile) -> Result<String, ExportError> {
        let names = Names::from(doc);
        let mut assignments_per_cue: BTreeMap<Id, Vec<(String, u32)>> = BTreeMap::new();
        for assignment in &doc.channel_assignments {
            assignments_per_cue
                .entry(assignment.cue_id)
                .or_default()
                .push((
                    names.device(assignment.device_id).to_owned(),
                    assignment.channel,
                ));
        }

        let mut rows: Vec<(SortKey, Vec<String>)> = Vec::new();
        for cue in &doc.cues {
            let base = || {
                vec![
                    cue.time.get().to_string(),
                    names.position(cue.position_id).to_owned(),
                    names.effect(cue.effect_id).to_owned(),
                    cue.product_id
                        .map(|p| names.product(p).to_owned())
                        .unwrap_or_default(),
                    cue.product_id
                        .and_then(|p| names.caliber(p))
                        .unwrap_or_default(),
                    cue.quantity.to_string(),
                ]
            };
            let key = |channel: Option<u32>| SortKey {
                time_us: cue.time.get(),
                position: names.position(cue.position_id).to_owned(),
                cue_id: cue.id.to_string(),
                channel,
            };
            match assignments_per_cue.get(&cue.id) {
                Some(channels) => {
                    for (device, channel) in channels {
                        let mut row = base();
                        row.push(device.clone());
                        row.push(channel.to_string());
                        row.push(cue.tilt.get().to_string());
                        row.push(cue.azimuth.get().to_string());
                        row.push(cue.notes.clone().unwrap_or_default());
                        rows.push((key(Some(*channel)), row));
                    }
                }
                None => {
                    let mut row = base();
                    row.push(String::new()); // device
                    row.push(String::new()); // channel
                    row.push(cue.tilt.get().to_string());
                    row.push(cue.azimuth.get().to_string());
                    row.push(cue.notes.clone().unwrap_or_default());
                    rows.push((key(None), row));
                }
            }
        }

        // Numeric/total order — never lexical on stringified numbers.
        rows.sort_by(|(ka, _), (kb, _)| ka.cmp(kb));
        let mut out = String::from(GENERIC_CSV_HEADER);
        out.push('\n');
        for (index, (_, row)) in rows.iter().enumerate() {
            out.push_str(&(index + 1).to_string());
            for cell in row {
                out.push(',');
                out.push_str(&escape_csv(cell));
            }
            out.push('\n');
        }
        Ok(out)
    }
}

/// Total, deterministic row order: firing time, then position name, then
/// cue identity, then channel (unwired rows last for a given cue).
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct SortKey {
    time_us: u64,
    position: String,
    cue_id: String,
    channel: Option<u32>,
}

/// RFC 4180 escaping: quote when the cell contains `,`, `"`, `\n` or `\r`;
/// double the inner quotes.
fn escape_csv(cell: &str) -> String {
    if cell.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", cell.replace('"', "\"\""))
    } else {
        cell.to_owned()
    }
}

/// Id → display-name resolvers, tolerant of dangling references.
struct Names<'a> {
    doc: &'a PyraFile,
}

impl<'a> Names<'a> {
    fn from(doc: &'a PyraFile) -> Self {
        Self { doc }
    }

    fn position(&self, id: Id) -> &str {
        self.doc
            .positions
            .iter()
            .find(|p| p.id == id)
            .map_or("", |p| p.name.as_str())
    }

    fn effect(&self, id: Id) -> &str {
        self.doc
            .effects
            .iter()
            .find(|e| e.id == id)
            .map_or("", |e| e.name.as_str())
    }

    fn product(&self, id: Id) -> &str {
        self.doc
            .products
            .iter()
            .find(|p| p.id == id)
            .map_or("", |p| p.name.as_str())
    }

    fn caliber(&self, id: Id) -> Option<String> {
        self.doc
            .products
            .iter()
            .find(|p| p.id == id)
            .and_then(|p| p.caliber)
            .map(|c| c.get().to_string())
    }

    fn device(&self, id: Id) -> &str {
        self.doc
            .devices
            .iter()
            .find(|d| d.id == id)
            .map_or("", |d| d.name.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pyrafx_core::{Micros, Millimeters, Uuid};
    use pyrafx_model::{
        ChannelAssignment, Cue, Device, DeviceKind, EffectDef, EffectFamily, Point3, Position,
        Product, Show, Track, TrackKind,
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
            caliber: Some(Millimeters::new(75)),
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

    fn export(doc: &PyraFile) -> String {
        GenericCsv.export(doc).expect("export succeeds")
    }

    #[test]
    fn header_matches_the_documented_contract() {
        let out = export(&base_doc());
        assert_eq!(out, format!("{GENERIC_CSV_HEADER}\n"));
    }

    #[test]
    fn rows_are_sorted_by_time_with_index_after_sort() {
        let mut doc = base_doc();
        doc.cues.push(cue(2, 10));
        doc.cues.push(cue(1, 5)); // pushed out of order on purpose
        let out = export(&doc);
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 3);
        assert!(lines[1].starts_with("1,5000000,"), "{}", lines[1]);
        assert!(lines[2].starts_with("2,10000000,"), "{}", lines[2]);
    }

    #[test]
    fn full_row_carries_resolved_names_and_caliber() {
        let mut doc = base_doc();
        let mut c = cue(1, 5);
        c.product_id = Some(id(40));
        c.tilt = 15_000.into();
        doc.cues.push(c);
        doc.channel_assignments.push(ChannelAssignment {
            cue_id: id(101),
            device_id: id(50),
            channel: 7,
            extensions: Default::default(),
        });
        let out = export(&doc);
        let line = out.lines().nth(1).expect("one data row");
        assert_eq!(
            line,
            "1,5000000,Front A,Red peony,Peony 75mm,75,1,Module 1,7,15000,0,"
        );
    }

    #[test]
    fn unassigned_cue_gets_empty_device_and_channel() {
        let mut doc = base_doc();
        doc.cues.push(cue(1, 5));
        let line = export(&doc).lines().nth(1).unwrap().to_owned();
        assert_eq!(line, "1,5000000,Front A,Red peony,,,1,,,0,0,");
    }

    #[test]
    fn cue_wired_to_two_channels_produces_two_rows() {
        let mut doc = base_doc();
        doc.cues.push(cue(1, 5));
        for channel in [0, 1] {
            doc.channel_assignments.push(ChannelAssignment {
                cue_id: id(101),
                device_id: id(50),
                channel,
                extensions: Default::default(),
            });
        }
        let out = export(&doc);
        assert_eq!(out.lines().count(), 3);
        assert!(out.lines().nth(1).unwrap().ends_with(",0,0,0,"));
        assert!(out.lines().nth(2).unwrap().contains(",1,"));
    }

    #[test]
    fn cells_with_commas_quotes_and_newlines_are_escaped() {
        let mut doc = base_doc();
        let mut c = cue(1, 5);
        c.notes = Some("finale, \"big\"\nline2".to_owned());
        doc.cues.push(c);
        let out = export(&doc);
        assert!(out.contains("\"finale, \"\"big\"\"\nline2\""), "{out}");
    }

    #[test]
    fn dangling_references_render_as_empty_cells() {
        let mut doc = base_doc();
        let mut c = cue(1, 5);
        c.position_id = id(999);
        c.effect_id = id(998);
        c.product_id = Some(id(997));
        doc.cues.push(c);
        let line = export(&doc).lines().nth(1).unwrap().to_owned();
        assert_eq!(line, "1,5000000,,,,,1,,,0,0,");
    }

    #[test]
    fn dialect_registry_finds_generic_csv() {
        assert!(exporter_by_name("generic-csv").is_some());
        assert!(exporter_by_name("fwsim-pro").is_none());
        assert_eq!(available_dialects(), ["generic-csv"]);
        assert_eq!(
            exporter_by_name("generic-csv").unwrap().name(),
            "generic-csv"
        );
    }

    #[test]
    fn export_is_byte_deterministic() {
        let mut doc = base_doc();
        doc.cues.push(cue(1, 5));
        doc.cues.push(cue(2, 10));
        assert_eq!(export(&doc), export(&doc));
    }
}
