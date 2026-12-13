// SPDX-License-Identifier: GPL-3.0-only

use std::fmt;

/// A human-readable catalogue or theme validation failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    reason: String,
}

impl Error {
    /// Creates a failure with a reason suitable for the gallery.
    #[must_use]
    pub fn new(reason: impl Into<String>) -> Self {
        const MAX_REASON_BYTES: usize = 1024;
        let raw = reason.into();
        let mut reason = String::with_capacity(raw.len().min(MAX_REASON_BYTES));
        for line in raw.lines().map(str::trim).filter(|line| !line.is_empty()) {
            if !reason.is_empty() {
                reason.push(' ');
            }
            reason.push_str(line);
        }
        if reason.len() > MAX_REASON_BYTES {
            let mut end = 0;
            for (index, _) in reason.char_indices() {
                if index > MAX_REASON_BYTES {
                    break;
                }
                end = index;
            }
            reason.truncate(end);
            reason.push_str("...");
        }
        Self { reason }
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
