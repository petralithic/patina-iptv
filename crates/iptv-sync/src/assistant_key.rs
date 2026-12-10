//! A bounded assistant API credential with redacted diagnostics.

use std::fmt;
use zeroize::Zeroizing;

/// Longest model API key accepted by storage and device transfer, in bytes.
pub const MAX_ASSISTANT_KEY_BYTES: usize = 1024;

/// Model credential held in zeroizing memory. It has no display or wire serialization.
pub struct AssistantKey(Zeroizing<Vec<u8>>);

impl AssistantKey {
    /// Validates the printable ASCII value before it can enter a header or secure storage.
    pub fn new(bytes: Zeroizing<Vec<u8>>) -> Option<Self> {
        (!bytes.is_empty()
            && bytes.len() <= MAX_ASSISTANT_KEY_BYTES
            && bytes.iter().all(u8::is_ascii_graphic))
        .then_some(Self(bytes))
    }

    /// Borrows the credential for a secure store, a paired transport or model authorization.
    pub fn expose(&self) -> &str {
        // The constructor accepts only printable ASCII.
        std::str::from_utf8(&self.0).unwrap_or_default()
    }
}

impl fmt::Debug for AssistantKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("AssistantKey([redacted])")
    }
}
