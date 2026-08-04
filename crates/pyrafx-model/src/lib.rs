//! Data model of the PyraFX Show Format v0.1.
//!
//! This crate is the single source of truth of the format: the JSON Schema in
//! `schemas/v0.1/` is *generated* from these types (via `schemars`), and the
//! canonical byte representation is produced by [`canonical`]. See
//! `docs/spec/v0.1.md` for the human-readable specification.

pub mod canonical;
mod document;
pub mod entities;
mod error;
pub mod migrate;
mod strict;

pub use document::{json_schema, json_schema_string};
pub use entities::{
    Asset, AssetKind, ChannelAssignment, Color, Cue, Device, DeviceKind, EffectComponent,
    EffectDef, EffectFamily, Extensions, Point2, Point3, Position, Product, PyraFile, SafetyZone,
    SafetyZoneKind, Show, Track, TrackKind, VelocityDistribution,
};
pub use error::ModelError;
pub use pyrafx_core::{
    CoreError, Id, Micros, MilliDegrees, Milligrams, Millimeters, MmPerSec, Uuid,
};
