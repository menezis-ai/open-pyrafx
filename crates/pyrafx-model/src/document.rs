//! Parse / serialize entry points for `.pyra` documents.

use schemars::Schema;

use crate::canonical;
use crate::entities::PyraFile;
use crate::error::ModelError;
use crate::migrate;
use crate::strict;

impl PyraFile {
    /// Parses a `.pyra` document from a string.
    ///
    /// The raw JSON is parsed strictly (duplicate member names are rejected
    /// at every level, after escape decoding and NFC normalization — spec
    /// §6), migrated to the current format version, then deserialized.
    /// Foreign fields are captured in `extensions` maps and preserved
    /// losslessly.
    pub fn parse(input: &str) -> Result<Self, ModelError> {
        let raw = strict::from_str_checked(input).map_err(ModelError::from_serde)?;
        let migrated = migrate::migrate_document(raw)?;
        serde_json::from_value(migrated).map_err(ModelError::from_serde)
    }

    /// Serializes the document to its canonical byte representation.
    ///
    /// Byte-exact guarantees are documented in `docs/spec/v0.1.md`: sorted
    /// keys, NFC strings, two-space indent, LF endings, one trailing newline.
    pub fn to_canonical_string(&self) -> Result<String, ModelError> {
        canonical::to_canonical_string(self)
    }
}

/// Returns the JSON Schema of the PyraFX v0.1 format.
pub fn json_schema() -> Schema {
    schemars::schema_for!(PyraFile)
}

/// Returns the JSON Schema as a canonical string (same byte rules as `.pyra`
/// documents, so the committed schema file is stable and diffable).
pub fn json_schema_string() -> Result<String, ModelError> {
    canonical::to_canonical_string(&json_schema())
}

#[cfg(test)]
mod tests {
    use super::*;
    use pyrafx_core::{Micros, Uuid};

    fn minimal_json() -> String {
        format!(
            r#"{{
  "format_version": "0.1",
  "show": {{
    "id": "{}",
    "name": "Minimal",
    "duration": 60000000
  }}
}}"#,
            Uuid::nil()
        )
    }

    #[test]
    fn parse_minimal_document() {
        let doc = PyraFile::parse(&minimal_json()).expect("parses");
        assert_eq!(doc.show.name, "Minimal");
        assert_eq!(doc.show.duration, Micros::from_seconds(60));
        assert!(doc.cues.is_empty());
    }

    #[test]
    fn parse_rejects_non_json() {
        let err = PyraFile::parse("{ not json").unwrap_err();
        match err {
            ModelError::Parse { line, .. } => assert_eq!(line, 1),
            other => panic!("expected Parse, got {other}"),
        }
    }

    #[test]
    fn parse_rejects_missing_version() {
        let err = PyraFile::parse(r#"{ "show": {} }"#).unwrap_err();
        assert!(matches!(err, ModelError::MissingFormatVersion));
    }

    #[test]
    fn parse_rejects_type_mismatch_with_location() {
        let input = minimal_json().replace("60000000", "\"sixty\"");
        let err = PyraFile::parse(&input).unwrap_err();
        assert!(matches!(err, ModelError::Parse { .. }));
    }

    #[test]
    fn parse_rejects_duplicate_member_names() {
        let input =
            minimal_json().replace("\"name\": \"Minimal\"", "\"name\": \"A\", \"name\": \"B\"");
        let err = PyraFile::parse(&input).unwrap_err();
        match err {
            ModelError::Parse { message, .. } => {
                assert!(message.contains("duplicate JSON member name"), "{message}");
            }
            other => panic!("expected Parse, got {other}"),
        }
    }

    #[test]
    fn parse_rejects_duplicates_inside_extensions() {
        // Foreign data is preserved losslessly, but it still has to be
        // unambiguous JSON.
        let input =
            minimal_json().replace("\"show\"", "\"x_vendor\": {\"k\": 1, \"k\": 2}, \"show\"");
        let err = PyraFile::parse(&input).unwrap_err();
        assert!(matches!(err, ModelError::Parse { .. }));
    }

    #[test]
    fn unknown_root_fields_are_preserved() {
        let input =
            minimal_json().replace("\"show\"", "\"x_vendor_blob\": {\"a\": [1, 2]}, \"show\"");
        let doc = PyraFile::parse(&input).expect("parses");
        assert_eq!(
            doc.extensions.get("x_vendor_blob"),
            Some(&serde_json::json!({"a": [1, 2]}))
        );
        let out = doc.to_canonical_string().unwrap();
        assert!(out.contains("x_vendor_blob"));
    }

    #[test]
    fn schema_mentions_format_version_and_show() {
        let schema = json_schema_string().expect("schema string");
        assert!(schema.contains("format_version"));
        assert!(schema.contains("\"show\""));
    }

    #[test]
    fn committed_schema_is_in_sync() {
        // Anti-drift gate: schemas/v0.1/pyrafx.schema.json must be regenerated
        // (`pyrafx schema > schemas/v0.1/pyrafx.schema.json`) whenever the
        // model changes.
        let committed = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../schemas/v0.1/pyrafx.schema.json"
        ))
        .expect("committed schema exists");
        let generated = json_schema_string().expect("generated schema");
        assert_eq!(
            committed, generated,
            "schemas/v0.1/pyrafx.schema.json is stale: regenerate it with `pyrafx schema`"
        );
    }
}
