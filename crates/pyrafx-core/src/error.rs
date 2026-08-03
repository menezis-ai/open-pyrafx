use thiserror::Error;

/// Errors raised by `pyrafx-core` primitives.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum CoreError {
    /// An arithmetic operation overflowed its backing integer type.
    #[error("integer overflow in {operation}")]
    Overflow {
        /// Name of the operation that overflowed (e.g. `Micros::checked_add`).
        operation: &'static str,
    },

    /// A string could not be parsed as a valid [`crate::Id`].
    #[error("invalid id: {0}")]
    InvalidId(String),
}
