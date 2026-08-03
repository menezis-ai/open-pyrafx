use std::borrow::Cow;
use std::fmt;
use std::str::FromStr;

use schemars::{JsonSchema, Schema, SchemaGenerator};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use uuid::Uuid;

use crate::CoreError;

/// Stable unique identifier for every PyraFX entity.
///
/// Generated as UUIDv7 (time-ordered) when created by the tooling, but any
/// valid RFC 4122 UUID is accepted when parsing — foreign tools may use their
/// own generation scheme. Serialized as the canonical lowercase hyphenated
/// string form.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Id(Uuid);

impl Id {
    /// Generates a new time-ordered (UUIDv7) identifier.
    pub fn new() -> Self {
        Self(Uuid::now_v7())
    }

    /// Wraps an existing UUID.
    pub const fn from_uuid(uuid: Uuid) -> Self {
        Self(uuid)
    }

    /// Returns the underlying UUID.
    pub const fn as_uuid(&self) -> Uuid {
        self.0
    }
}

impl Default for Id {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0.as_hyphenated())
    }
}

impl FromStr for Id {
    type Err = CoreError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Uuid::parse_str(s)
            .map(Self)
            .map_err(|_| CoreError::InvalidId(s.to_owned()))
    }
}

impl Serialize for Id {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Id {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

impl JsonSchema for Id {
    fn schema_name() -> Cow<'static, str> {
        "Id".into()
    }

    fn json_schema(_gen: &mut SchemaGenerator) -> Schema {
        Schema::try_from(serde_json::json!({
            "type": "string",
            "format": "uuid",
            "pattern": "^[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}$"
        }))
        .expect("static Id schema is valid")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_ids_are_unique() {
        assert_ne!(Id::new(), Id::new());
    }

    #[test]
    fn default_matches_new() {
        let a = Id::default();
        let b = Id::new();
        assert_ne!(a, b);
    }

    #[test]
    fn display_roundtrip() {
        let id = Id::new();
        let parsed: Id = id.to_string().parse().expect("display output parses");
        assert_eq!(id, parsed);
    }

    #[test]
    fn from_uuid_roundtrip() {
        let u = Uuid::now_v7();
        let id = Id::from_uuid(u);
        assert_eq!(id.as_uuid(), u);
    }

    #[test]
    fn parse_rejects_garbage() {
        let err = "not-a-uuid".parse::<Id>().unwrap_err();
        assert_eq!(err, CoreError::InvalidId("not-a-uuid".to_owned()));
        assert!(err.to_string().contains("invalid id"));
    }

    #[test]
    fn parse_accepts_uppercase() {
        let id = Id::new();
        let upper = id.to_string().to_uppercase();
        let parsed: Id = upper.parse().expect("uppercase uuid parses");
        assert_eq!(id, parsed);
    }

    #[test]
    fn serde_serializes_as_string() {
        let id = Id::new();
        let json = serde_json::to_string(&id).expect("serialize");
        assert_eq!(json, format!("\"{id}\""));
        let back: Id = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(id, back);
    }

    #[test]
    fn serde_rejects_invalid_string() {
        let err = serde_json::from_str::<Id>("\"nope\"").unwrap_err();
        assert!(err.to_string().contains("invalid id"));
    }

    #[test]
    fn schema_is_uuid_string() {
        let schema = schemars::schema_for!(Id);
        let json = serde_json::to_value(&schema).expect("schema to value");
        assert_eq!(json["type"], "string");
        assert_eq!(json["format"], "uuid");
    }
}
