//! Format versioning and migrations.
//!
//! The format version lives in the root `format_version` field. This build of
//! the library reads [`CURRENT_VERSION`] natively; older documents are
//! upgraded in-memory through the [`MIGRATIONS`] chain before
//! deserialization. Documents from the *future* are rejected explicitly.

use serde_json::Value;

use crate::error::ModelError;

/// Format version this build reads and writes natively.
pub const CURRENT_VERSION: &str = "0.1";

/// A single step in the migration chain.
pub trait Migration: Send + Sync {
    /// Version this migration upgrades *from*.
    fn source_version(&self) -> &str;
    /// Version this migration upgrades *to*.
    fn target_version(&self) -> &str;
    /// Transforms the raw JSON document.
    fn migrate(&self, document: Value) -> Result<Value, ModelError>;
}

/// Registered migrations, oldest to newest. Empty for v0.1: it is the
/// baseline every future migration chain starts from.
pub const MIGRATIONS: &[&dyn Migration] = &[];

/// Brings a raw JSON document up to [`CURRENT_VERSION`].
pub fn migrate_document(document: Value) -> Result<Value, ModelError> {
    migrate_with(document, MIGRATIONS)
}

fn version_of(document: &Value) -> Result<&str, ModelError> {
    document
        .get("format_version")
        .and_then(Value::as_str)
        .ok_or(ModelError::MissingFormatVersion)
}

fn migrate_with(mut document: Value, registry: &[&dyn Migration]) -> Result<Value, ModelError> {
    // A migration chain longer than the registry means a cycle: refuse.
    for _ in 0..=registry.len() {
        let version = version_of(&document)?.to_owned();
        if version == CURRENT_VERSION {
            return Ok(document);
        }
        let migration = registry
            .iter()
            .find(|m| m.source_version() == version)
            .ok_or_else(|| ModelError::UnsupportedVersion(version.clone()))?;
        document = migration
            .migrate(document)
            .map_err(|e| ModelError::MigrationFailed {
                from: version.clone(),
                to: migration.target_version().to_owned(),
                reason: e.to_string(),
            })?;
    }
    Err(ModelError::MigrationFailed {
        from: "unknown".to_owned(),
        to: CURRENT_VERSION.to_owned(),
        reason: "migration cycle detected".to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    struct FakeZeroToPointOne;

    impl Migration for FakeZeroToPointOne {
        fn source_version(&self) -> &str {
            "0.0"
        }

        fn target_version(&self) -> &str {
            "0.1"
        }

        fn migrate(&self, mut document: Value) -> Result<Value, ModelError> {
            document["format_version"] = json!("0.1");
            Ok(document)
        }
    }

    struct FailingMigration;

    impl Migration for FailingMigration {
        fn source_version(&self) -> &str {
            "0.0"
        }

        fn target_version(&self) -> &str {
            "0.1"
        }

        fn migrate(&self, _document: Value) -> Result<Value, ModelError> {
            Err(ModelError::Serialize("boom".to_owned()))
        }
    }

    #[test]
    fn current_version_passes_through() {
        let doc = json!({ "format_version": "0.1", "show": {} });
        let out = migrate_document(doc.clone()).unwrap();
        assert_eq!(out, doc);
    }

    #[test]
    fn missing_version_is_rejected() {
        let err = migrate_document(json!({ "show": {} })).unwrap_err();
        assert!(matches!(err, ModelError::MissingFormatVersion));
    }

    #[test]
    fn future_version_is_rejected() {
        let err = migrate_document(json!({ "format_version": "9.9" })).unwrap_err();
        assert!(matches!(err, ModelError::UnsupportedVersion(v) if v == "9.9"));
    }

    #[test]
    fn registry_chain_upgrades_document() {
        let registry: &[&dyn Migration] = &[&FakeZeroToPointOne];
        let out = migrate_with(json!({ "format_version": "0.0" }), registry).unwrap();
        assert_eq!(out["format_version"], "0.1");
    }

    #[test]
    fn failing_migration_reports_from_and_to() {
        let registry: &[&dyn Migration] = &[&FailingMigration];
        let err = migrate_with(json!({ "format_version": "0.0" }), registry).unwrap_err();
        match err {
            ModelError::MigrationFailed { from, to, reason } => {
                assert_eq!(from, "0.0");
                assert_eq!(to, "0.1");
                assert!(reason.contains("boom"));
            }
            other => panic!("expected MigrationFailed, got {other}"),
        }
    }

    #[test]
    fn error_messages_are_human_readable() {
        assert!(
            ModelError::MissingFormatVersion
                .to_string()
                .contains("format_version")
        );
        assert!(
            ModelError::UnsupportedVersion("2.0".to_owned())
                .to_string()
                .contains("2.0")
        );
    }
}
