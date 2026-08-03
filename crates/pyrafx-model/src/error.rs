use thiserror::Error;

/// Errors raised while parsing, serializing or migrating a `.pyra` document.
#[derive(Debug, Error)]
pub enum ModelError {
    /// The input is not valid JSON or does not match the v0.1 data model.
    #[error("parse error at line {line}, column {column}: {message}")]
    Parse {
        /// 1-based line number reported by the JSON parser.
        line: usize,
        /// 1-based column number reported by the JSON parser.
        column: usize,
        /// Human-readable parser message.
        message: String,
    },

    /// Serialization to the canonical form failed.
    #[error("serialization error: {0}")]
    Serialize(String),

    /// The document has no `format_version` field.
    #[error("missing `format_version` field")]
    MissingFormatVersion,

    /// The document declares a version this build cannot read, and no
    /// migration path exists.
    #[error("unsupported format version: {0}")]
    UnsupportedVersion(String),

    /// A registered migration failed while transforming the document.
    #[error("migration {from} → {to} failed: {reason}")]
    MigrationFailed {
        /// Source version of the failed migration.
        from: String,
        /// Target version of the failed migration.
        to: String,
        /// Reason reported by the migration.
        reason: String,
    },
}

impl ModelError {
    /// Builds a [`ModelError::Parse`] from a `serde_json` error.
    pub(crate) fn from_serde(err: serde_json::Error) -> Self {
        Self::Parse {
            line: err.line(),
            column: err.column(),
            message: err.to_string(),
        }
    }
}
