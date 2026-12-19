// SPDX-License-Identifier: GPL-3.0-only

use std::fmt;

/// A human-readable catalogue or theme validation failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    reason: String,
    io_kind: Option<std::io::ErrorKind>,
    incompatible: bool,
}

impl Error {
    /// Creates a failure with a reason suitable for the gallery.
    #[must_use]
    pub fn new(reason: impl Into<String>) -> Self {
        const MAX_REASON_BYTES: usize = 1024;
        const ELLIPSIS: &str = "...";
        let raw = reason.into();
        let mut reason = raw.split_whitespace().collect::<Vec<_>>().join(" ");
        if reason.is_empty() {
            reason.clear();
            reason.push_str("validation failed");
        }
        if reason.len() > MAX_REASON_BYTES {
            let mut end = MAX_REASON_BYTES - ELLIPSIS.len();
            while end > 0 && !reason.is_char_boundary(end) {
                end -= 1;
            }
            reason.truncate(end);
            reason.push_str(ELLIPSIS);
        }
        Self {
            reason,
            io_kind: None,
            incompatible: false,
        }
    }

    #[must_use]
    pub fn incompatible(reason: impl Into<String>) -> Self {
        let mut failure = Self::new(reason);
        failure.incompatible = true;
        failure
    }

    #[must_use]
    pub const fn is_incompatible(&self) -> bool {
        self.incompatible
    }

    #[must_use]
    pub fn from_io(reason: impl Into<String>, error: &std::io::Error) -> Self {
        let mut failure = Self::new(reason);
        failure.io_kind = Some(error.kind());
        failure
    }

    #[must_use]
    pub const fn io_kind(&self) -> Option<std::io::ErrorKind> {
        self.io_kind
    }

    /// Returns the reason without any internal or environment paths.
    #[must_use]
    pub fn reason(&self) -> &str {
        &self.reason
    }
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.reason)
    }
}

impl std::error::Error for Error {}

#[cfg(test)]
mod tests {
    use super::Error;

    #[test]
    fn flattens_whitespace_and_newlines() {
        let error = Error::new("first line\n\r\n\tsecond   line");
        assert_eq!(error.reason(), "first line second line");
    }

    #[test]
    fn gives_empty_errors_a_reason() {
        assert_eq!(Error::new("\n\t\r").reason(), "validation failed");
    }

    #[test]
    fn keeps_a_reason_at_the_limit_without_ellipsis() {
        let error = Error::new("a".repeat(1024));
        assert_eq!(error.reason().len(), 1024);
        assert!(!error.reason().ends_with("..."));
    }

    #[test]
    fn counts_the_ellipsis_inside_the_limit() {
        let error = Error::new("a".repeat(1025));
        assert_eq!(error.reason().len(), 1024);
        assert!(error.reason().ends_with("..."));
    }

    #[test]
    fn truncates_long_utf8_at_a_character_boundary() {
        let error = Error::new("é".repeat(800));
        assert!(error.reason().len() <= 1024);
        assert!(error.reason().ends_with("..."));
    }
}
