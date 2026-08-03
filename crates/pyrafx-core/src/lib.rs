//! Core primitives of the PyraFX Show Format.
//!
//! Everything in this crate is free of floating-point arithmetic. Time is an
//! integer number of microseconds ([`Micros`]), distances are integer
//! millimeters ([`Millimeters`]), angles are integer milli-degrees
//! ([`MilliDegrees`]). This is a safety requirement: a show serialized on one
//! machine must hash, compare and simulate identically on every other
//! machine.

mod error;
mod id;
mod units;

pub use error::CoreError;
pub use id::Id;
pub use units::{Micros, MilliDegrees, Milligrams, Millimeters, MmPerSec};
pub use uuid::Uuid;
