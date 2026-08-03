//! PyraFX Show Format v0.1 entities.
//!
//! Every entity carries an `extensions` map captured with `#[serde(flatten)]`:
//! fields written by foreign tools that PyraFX does not know are preserved
//! verbatim through a read/write cycle. This lossless round-trip policy is
//! part of the format contract (see `docs/spec/v0.1.md`).

use std::collections::BTreeMap;

use pyrafx_core::{Id, Micros, MilliDegrees, Milligrams, Millimeters, MmPerSec};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Bag of foreign fields preserved losslessly.
pub type Extensions = BTreeMap<String, Value>;

/// Root document of a `.pyra` file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PyraFile {
    /// Version of the PyraFX format, e.g. `"0.1"`.
    pub format_version: String,
    /// Show metadata.
    #[serde(rename = "show")]
    pub show: Show,
    /// Timeline tracks (music, cues, markers).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tracks: Vec<Track>,
    /// Cues: what fires, when, from where.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cues: Vec<Cue>,
    /// Generic parametric effect definitions.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<EffectDef>,
    /// Inventory products (concrete purchasable articles).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub products: Vec<Product>,
    /// Firing positions on the site.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub positions: Vec<Position>,
    /// Firing devices (modules, controllers).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub devices: Vec<Device>,
    /// Channel assignments linking cues to device channels.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub channel_assignments: Vec<ChannelAssignment>,
    /// Safety zones drawn on the site plan.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub safety_zones: Vec<SafetyZone>,
    /// External assets (audio, 3D models, maps, documents).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assets: Vec<Asset>,
    /// Foreign root-level fields, preserved losslessly.
    #[serde(flatten)]
    pub extensions: Extensions,
}

impl PyraFile {
    /// Creates an empty document for the current format version.
    pub fn new(show: Show) -> Self {
        Self {
            format_version: crate::migrate::CURRENT_VERSION.to_owned(),
            show,
            tracks: Vec::new(),
            cues: Vec::new(),
            effects: Vec::new(),
            products: Vec::new(),
            positions: Vec::new(),
            devices: Vec::new(),
            channel_assignments: Vec::new(),
            safety_zones: Vec::new(),
            assets: Vec::new(),
            extensions: Extensions::new(),
        }
    }
}

/// Show metadata block.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Show {
    /// Stable show identifier.
    pub id: Id,
    /// Human-readable show name.
    pub name: String,
    /// Show author or company.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    /// Free-form description.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Tool that produced the file, e.g. `"pyrafx-cli 0.1.0"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_with: Option<String>,
    /// Total show duration.
    pub duration: Micros,
    /// Foreign fields, preserved losslessly.
    #[serde(flatten)]
    pub extensions: Extensions,
}

/// Kind of timeline track.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TrackKind {
    /// Musical track (references an audio asset).
    Music,
    /// Pure cue track.
    Cue,
    /// Marker/annotation track.
    Marker,
}

/// A timeline track.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Track {
    /// Stable track identifier.
    pub id: Id,
    /// Human-readable track name.
    pub name: String,
    /// Track kind.
    pub kind: TrackKind,
    /// Audio asset backing this track (music tracks only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset_id: Option<Id>,
    /// Foreign fields, preserved losslessly.
    #[serde(flatten)]
    pub extensions: Extensions,
}

/// A single firing event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Cue {
    /// Stable cue identifier.
    pub id: Id,
    /// Track this cue belongs to.
    pub track_id: Id,
    /// Generic effect definition used.
    pub effect_id: Id,
    /// Firing position.
    pub position_id: Id,
    /// Concrete product fired, if linked to inventory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub product_id: Option<Id>,
    /// Firing time relative to show start.
    pub time: Micros,
    /// Number of items fired simultaneously (default 1).
    #[serde(default = "default_quantity")]
    pub quantity: u32,
    /// Tilt from vertical, in milli-degrees (positive = towards azimuth).
    #[serde(default, skip_serializing_if = "is_zero_millidegrees")]
    pub tilt: MilliDegrees,
    /// Firing azimuth, normalized to `[0, 360_000)` milli-degrees.
    #[serde(default, skip_serializing_if = "is_zero_millidegrees")]
    pub azimuth: MilliDegrees,
    /// Free-form annotation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    /// Foreign fields, preserved losslessly.
    #[serde(flatten)]
    pub extensions: Extensions,
}

const fn default_quantity() -> u32 {
    1
}

const fn is_zero_millidegrees(value: &MilliDegrees) -> bool {
    value.get() == 0
}

/// Family of a generic effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EffectFamily {
    /// Aerial shell (launch, delay, burst).
    Shell,
    /// Ground mine (single ejection).
    Mine,
    /// Rising comet.
    Comet,
    /// Sustained fountain.
    Fountain,
    /// Anything else.
    Custom,
}

/// Velocity distribution of ejected particles. All parameters are integer
/// millimeters per second; random draws are driven by the effect `seed`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "distribution", rename_all = "snake_case")]
pub enum VelocityDistribution {
    /// Every particle gets exactly this velocity.
    Constant {
        /// Ejection velocity.
        value: MmPerSec,
    },
    /// Uniform draw in `[min, max]`.
    Uniform {
        /// Lower bound.
        min: MmPerSec,
        /// Upper bound.
        max: MmPerSec,
    },
    /// Truncated normal draw with mean and standard deviation.
    Normal {
        /// Mean velocity.
        mean: MmPerSec,
        /// Standard deviation.
        sigma: MmPerSec,
    },
}

/// RGB star color.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Color {
    /// Red channel.
    pub r: u8,
    /// Green channel.
    pub g: u8,
    /// Blue channel.
    pub b: u8,
}

/// One stage of a parametric effect graph.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EffectComponent {
    /// Ascent phase.
    Launch {
        /// Ejection velocity.
        velocity: MmPerSec,
        /// Number of trail particles.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        trail_particles: Option<u32>,
    },
    /// Waiting phase between two stages.
    Delay {
        /// Delay duration.
        duration: Micros,
    },
    /// Explosion phase.
    Burst {
        /// Number of stars.
        particle_count: u32,
        /// Star ejection velocity distribution.
        velocity: VelocityDistribution,
        /// Star lifetime.
        lifetime: Micros,
        /// Star color.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        star_color: Option<Color>,
    },
    /// Smoke phase.
    Smoke {
        /// Number of smoke particles.
        particle_count: u32,
        /// Smoke particle lifetime.
        lifetime: Micros,
    },
    /// Sound event bound to an audio asset.
    Sound {
        /// Referenced audio asset.
        asset_id: Id,
        /// Delay after stage start before the sound plays.
        delay: Micros,
    },
}

/// A generic, parametric effect definition.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EffectDef {
    /// Stable effect identifier.
    pub id: Id,
    /// Human-readable effect name.
    pub name: String,
    /// Effect family.
    pub family: EffectFamily,
    /// PRNG seed driving every random draw of this effect. Part of the file:
    /// the same show renders the same choreography on every machine.
    pub seed: u64,
    /// Ordered effect stages.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub components: Vec<EffectComponent>,
    /// Approximate mass of the article, for safety computations.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mass: Option<Milligrams>,
    /// Foreign fields, preserved losslessly.
    #[serde(flatten)]
    pub extensions: Extensions,
}

/// A concrete purchasable product in inventory.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Product {
    /// Stable product identifier.
    pub id: Id,
    /// Product name.
    pub name: String,
    /// Manufacturer or brand.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manufacturer: Option<String>,
    /// Caliber (diameter) of the article.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caliber: Option<Millimeters>,
    /// Generic effect this product implements.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect_id: Option<Id>,
    /// OpenPyroDB article identifier (e.g. `"opdb:peony-75-red-generic"`),
    /// linking the product to its eco/chem/acoustic profile for PyraScore.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub openpyrodb_id: Option<String>,
    /// Unit price in cents of `currency`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit_price_cents: Option<u64>,
    /// ISO 4217 currency code, e.g. `"EUR"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub currency: Option<String>,
    /// Foreign fields, preserved losslessly.
    #[serde(flatten)]
    pub extensions: Extensions,
}

/// 3D point in millimeters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Point3 {
    /// East-west axis.
    pub x: Millimeters,
    /// North-south axis.
    pub y: Millimeters,
    /// Altitude axis.
    pub z: Millimeters,
}

/// 2D point in millimeters (site plan).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Point2 {
    /// East-west axis.
    pub x: Millimeters,
    /// North-south axis.
    pub y: Millimeters,
}

/// A firing position on the site.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Position {
    /// Stable position identifier.
    pub id: Id,
    /// Human-readable name (e.g. `"Front A"`).
    pub name: String,
    /// Coordinates on the site reference frame.
    pub coordinates: Point3,
    /// Minimum interval between two shots that reuse this position's tubes
    /// (manual reload of shells). Absent = the default window documented in
    /// `docs/spec/v0.1.md` (rule W004) applies.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reload_time: Option<Micros>,
    /// Free-form annotation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    /// Foreign fields, preserved losslessly.
    #[serde(flatten)]
    pub extensions: Extensions,
}

/// Kind of firing device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DeviceKind {
    /// Firing module with N channels.
    FiringModule,
    /// Controller driving several modules.
    Controller,
}

/// A firing device (module or controller).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Device {
    /// Stable device identifier.
    pub id: Id,
    /// Human-readable device name.
    pub name: String,
    /// Device kind.
    pub kind: DeviceKind,
    /// Number of firing channels.
    pub channel_count: u32,
    /// Minimum interval between two pulses fired by this device (capacitor
    /// recharge on stepper modules). Absent = no constraint declared and
    /// validation rule W005 stays off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel_recharge: Option<Micros>,
    /// Free-form protocol hint (e.g. `"generic-csv"`). The format stays
    /// vendor-neutral: vendor dialects live in export plugins.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protocol_hint: Option<String>,
    /// Foreign fields, preserved losslessly.
    #[serde(flatten)]
    pub extensions: Extensions,
}

/// Assignment of one cue to one device channel.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChannelAssignment {
    /// Cue being wired.
    pub cue_id: Id,
    /// Device firing the cue.
    pub device_id: Id,
    /// Channel index on the device, `0..channel_count`.
    pub channel: u32,
    /// Foreign fields, preserved losslessly.
    #[serde(flatten)]
    pub extensions: Extensions,
}

/// Kind of safety zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SafetyZoneKind {
    /// Fallout zone for debris.
    Fallout,
    /// Exclusion zone (nobody inside during the show).
    Exclusion,
    /// Audience zone.
    Audience,
    /// Firing zone (around the positions).
    Firing,
}

/// A polygonal safety zone on the site plan.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SafetyZone {
    /// Stable zone identifier.
    pub id: Id,
    /// Zone kind.
    pub kind: SafetyZoneKind,
    /// Polygon vertices (at least 3), in order.
    pub polygon: Vec<Point2>,
    /// Foreign fields, preserved losslessly.
    #[serde(flatten)]
    pub extensions: Extensions,
}

/// Kind of external asset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AssetKind {
    /// Audio file (music, sound effects).
    Audio,
    /// 3D model (site, stage).
    Model,
    /// Site map or background image.
    Map,
    /// Any other document.
    Document,
}

/// An external asset referenced by the show. Assets live outside the `.pyra`
/// file; the document only carries their URI and optional integrity hash.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Asset {
    /// Stable asset identifier.
    pub id: Id,
    /// Asset kind.
    pub kind: AssetKind,
    /// URI relative to the `.pyra` file, or absolute URI.
    pub uri: String,
    /// Lowercase hex SHA-256 of the asset bytes, for integrity checks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    /// Media duration (audio assets).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<Micros>,
    /// Foreign fields, preserved losslessly.
    #[serde(flatten)]
    pub extensions: Extensions,
}

#[cfg(test)]
mod tests {
    use super::*;
    use pyrafx_core::Uuid;

    fn sample_show() -> Show {
        Show {
            id: Id::from_uuid(Uuid::nil()),
            name: "Test".to_owned(),
            author: None,
            description: None,
            created_with: None,
            duration: Micros::from_seconds(60),
            extensions: Extensions::new(),
        }
    }

    #[test]
    fn new_document_has_current_version() {
        let doc = PyraFile::new(sample_show());
        assert_eq!(doc.format_version, crate::migrate::CURRENT_VERSION);
        assert!(doc.tracks.is_empty());
        assert!(doc.extensions.is_empty());
    }

    #[test]
    fn empty_collections_are_skipped_in_serialization() {
        let doc = PyraFile::new(sample_show());
        let json = serde_json::to_value(&doc).expect("to value");
        assert!(json.get("tracks").is_none());
        assert!(json.get("cues").is_none());
        assert!(json.get("show").is_some());
    }

    #[test]
    fn cue_quantity_defaults_to_one() {
        let json = serde_json::json!({
            "id": Uuid::nil(),
            "track_id": Uuid::nil(),
            "effect_id": Uuid::nil(),
            "position_id": Uuid::nil(),
            "time": 0
        });
        let cue: Cue = serde_json::from_value(json).expect("cue parses");
        assert_eq!(cue.quantity, 1);
        assert_eq!(cue.tilt, MilliDegrees::ZERO);
    }

    #[test]
    fn foreign_fields_are_captured_in_extensions() {
        let json = serde_json::json!({
            "id": Uuid::nil(),
            "name": "Front A",
            "coordinates": { "x": 0, "y": 0, "z": 0 },
            "fwsim_internal_id": 42
        });
        let position: Position = serde_json::from_value(json).expect("position parses");
        assert_eq!(
            position.extensions.get("fwsim_internal_id"),
            Some(&serde_json::json!(42))
        );
        let reserialized = serde_json::to_value(&position).expect("to value");
        assert_eq!(reserialized["fwsim_internal_id"], 42);
    }

    #[test]
    fn effect_component_uses_type_tag() {
        let component = EffectComponent::Delay {
            duration: Micros::from_seconds(2),
        };
        let json = serde_json::to_value(component).expect("to value");
        assert_eq!(json["type"], "delay");
        assert_eq!(json["duration"], 2_000_000);
    }

    #[test]
    fn velocity_distribution_uses_distribution_tag() {
        let dist = VelocityDistribution::Normal {
            mean: MmPerSec::from_meters_per_second(42),
            sigma: MmPerSec::new(3_500),
        };
        let json = serde_json::to_value(dist).expect("to value");
        assert_eq!(json["distribution"], "normal");
        assert_eq!(json["mean"], 42_000);
    }

    #[test]
    fn enums_serialize_snake_case() {
        assert_eq!(
            serde_json::to_value(TrackKind::Music).unwrap(),
            serde_json::json!("music")
        );
        assert_eq!(
            serde_json::to_value(EffectFamily::Shell).unwrap(),
            serde_json::json!("shell")
        );
        assert_eq!(
            serde_json::to_value(SafetyZoneKind::Fallout).unwrap(),
            serde_json::json!("fallout")
        );
        assert_eq!(
            serde_json::to_value(AssetKind::Audio).unwrap(),
            serde_json::json!("audio")
        );
        assert_eq!(
            serde_json::to_value(DeviceKind::FiringModule).unwrap(),
            serde_json::json!("firing_module")
        );
    }
}
