use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::CoreError;

macro_rules! si_newtype {
    (
        $(#[$meta:meta])*
        $name:ident, $backing:ty, $unit:literal
    ) => {
        $(#[$meta])*
        #[derive(
            Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash,
            Serialize, Deserialize, JsonSchema,
        )]
        #[serde(transparent)]
        #[schemars(transparent)]
        pub struct $name(pub $backing);

        impl $name {
            /// Zero value of this quantity.
            pub const ZERO: Self = Self(0);

            /// Wraps a raw integer value expressed in the canonical unit.
            pub const fn new(value: $backing) -> Self {
                Self(value)
            }

            /// Returns the raw integer value in the canonical unit.
            pub const fn get(self) -> $backing {
                self.0
            }

            /// Checked addition. Returns [`CoreError::Overflow`] on overflow.
            pub fn checked_add(self, rhs: Self) -> Result<Self, CoreError> {
                self.0
                    .checked_add(rhs.0)
                    .map(Self)
                    .ok_or(CoreError::Overflow {
                        operation: concat!(stringify!($name), "::checked_add"),
                    })
            }

            /// Checked subtraction. Returns [`CoreError::Overflow`] on overflow.
            pub fn checked_sub(self, rhs: Self) -> Result<Self, CoreError> {
                self.0
                    .checked_sub(rhs.0)
                    .map(Self)
                    .ok_or(CoreError::Overflow {
                        operation: concat!(stringify!($name), "::checked_sub"),
                    })
            }

            /// Saturating subtraction, clamped at the backing type's bounds.
            pub fn saturating_sub(self, rhs: Self) -> Self {
                Self(self.0.saturating_sub(rhs.0))
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{} {}", self.0, $unit)
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::ZERO
            }
        }

        impl From<$backing> for $name {
            fn from(value: $backing) -> Self {
                Self(value)
            }
        }
    };
}

si_newtype! {
    /// Time offset or duration, in microseconds (`1 s = 1_000_000 µs`).
    ///
    /// The canonical time unit of the PyraFX format. Firing times, cue times
    /// and durations are always integer microseconds — never floats, never
    /// frame counts, never "seconds with decimals".
    Micros, u64, "µs"
}

si_newtype! {
    /// Distance or length, in millimeters.
    Millimeters, i64, "mm"
}

si_newtype! {
    /// Angle, in milli-degrees (`1° = 1_000 m°`, full turn = `360_000 m°`).
    ///
    /// Azimuths are normalized to `[0, 360_000)`; tilts may be negative
    /// (firing away from vertical).
    MilliDegrees, i32, "m°"
}

si_newtype! {
    /// Mass, in milligrams.
    Milligrams, u64, "mg"
}

si_newtype! {
    /// Velocity, in millimeters per second.
    MmPerSec, i64, "mm/s"
}

impl Micros {
    /// Builds a duration from whole seconds.
    pub const fn from_seconds(seconds: u64) -> Self {
        Self(seconds * 1_000_000)
    }

    /// Builds a duration from whole milliseconds.
    pub const fn from_millis(millis: u64) -> Self {
        Self(millis * 1_000)
    }

    /// Whole seconds part of this duration.
    pub const fn as_whole_seconds(self) -> u64 {
        self.0 / 1_000_000
    }
}

impl Millimeters {
    /// Builds a distance from whole meters.
    pub const fn from_meters(meters: i64) -> Self {
        Self(meters * 1_000)
    }
}

impl MilliDegrees {
    /// Milli-degrees in one full turn.
    pub const FULL_TURN: i32 = 360_000;

    /// Builds an angle from whole degrees.
    pub const fn from_degrees(degrees: i32) -> Self {
        Self(degrees * 1_000)
    }

    /// Normalizes an azimuth into `[0, 360_000)`.
    pub fn normalized_azimuth(self) -> Self {
        Self(self.0.rem_euclid(Self::FULL_TURN))
    }
}

impl Milligrams {
    /// Builds a mass from whole grams.
    pub const fn from_grams(grams: u64) -> Self {
        Self(grams * 1_000)
    }
}

impl MmPerSec {
    /// Builds a velocity from whole meters per second.
    pub const fn from_meters_per_second(mps: i64) -> Self {
        Self(mps * 1_000)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn micros_conversions() {
        assert_eq!(Micros::from_seconds(2).get(), 2_000_000);
        assert_eq!(Micros::from_millis(1500).get(), 1_500_000);
        assert_eq!(Micros::from_seconds(2).as_whole_seconds(), 2);
        assert_eq!(Micros::from_millis(1_999).as_whole_seconds(), 1);
    }

    #[test]
    fn checked_add_and_sub() {
        let a = Micros::from_seconds(1);
        let b = Micros::from_millis(500);
        assert_eq!(a.checked_add(b).unwrap(), Micros::new(1_500_000));
        assert_eq!(a.checked_sub(b).unwrap(), Micros::new(500_000));
        assert!(a.checked_sub(Micros::from_seconds(2)).is_err());
    }

    #[test]
    fn checked_add_overflow_detected() {
        let max = Micros::new(u64::MAX);
        let err = max.checked_add(Micros::new(1)).unwrap_err();
        assert_eq!(
            err,
            CoreError::Overflow {
                operation: "Micros::checked_add"
            }
        );
        assert!(err.to_string().contains("overflow"));
    }

    #[test]
    fn saturating_sub_clamps_at_zero() {
        let a = Micros::from_seconds(1);
        assert_eq!(a.saturating_sub(Micros::from_seconds(5)), Micros::ZERO);
    }

    #[test]
    fn millimeters_from_meters() {
        assert_eq!(Millimeters::from_meters(-3).get(), -3_000);
    }

    #[test]
    fn millidegrees_normalization() {
        assert_eq!(
            MilliDegrees::from_degrees(370).normalized_azimuth(),
            MilliDegrees::from_degrees(10)
        );
        assert_eq!(
            MilliDegrees::from_degrees(-10).normalized_azimuth(),
            MilliDegrees::from_degrees(350)
        );
        assert_eq!(MilliDegrees::ZERO.normalized_azimuth(), MilliDegrees::ZERO);
    }

    #[test]
    fn milligrams_from_grams() {
        assert_eq!(Milligrams::from_grams(42).get(), 42_000);
    }

    #[test]
    fn mm_per_sec_from_mps() {
        assert_eq!(MmPerSec::from_meters_per_second(45).get(), 45_000);
    }

    #[test]
    fn display_shows_unit() {
        assert_eq!(Micros::from_seconds(1).to_string(), "1000000 µs");
        assert_eq!(Millimeters::new(250).to_string(), "250 mm");
        assert_eq!(MilliDegrees::from_degrees(15).to_string(), "15000 m°");
        assert_eq!(Milligrams::new(500).to_string(), "500 mg");
        assert_eq!(MmPerSec::new(42_000).to_string(), "42000 mm/s");
    }

    #[test]
    fn ordering_is_backing_order() {
        assert!(Micros::from_millis(1) < Micros::from_seconds(1));
        assert!(Millimeters::new(-5) < Millimeters::ZERO);
    }

    #[test]
    fn serde_is_transparent() {
        let json = serde_json::to_string(&Micros::new(3_200_000)).unwrap();
        assert_eq!(json, "3200000");
        let back: Micros = serde_json::from_str(&json).unwrap();
        assert_eq!(back, Micros::new(3_200_000));
    }

    #[test]
    fn from_raw_backing() {
        let m: Millimeters = 1_250.into();
        assert_eq!(m, Millimeters::new(1_250));
    }

    #[test]
    fn schema_is_plain_integer() {
        let schema = schemars::schema_for!(Micros);
        let json = serde_json::to_value(&schema).unwrap();
        assert_eq!(json["type"], "integer");
    }
}
