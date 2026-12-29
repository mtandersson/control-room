use std::fmt;

/// Redacting wrapper for runtime credentials, full upstream request URLs, headers
/// or untrusted provider failures. Intentionally not serializable and not `Deref`.
/// If a transport error embeds the request URL, wrap/discard the whole error,
/// including its source chain, instead of trying to strip known query parameters.
pub struct Confidential<T>(T);

impl<T> Confidential<T> {
    pub fn new(value: T) -> Self {
        Self(value)
    }

    /// Borrow only to send an authorized upstream request over HTTPS, never for
    /// diagnostics. Build cache keys from trusted series IDs, not request URLs.
    pub fn expose_to_transport(&self) -> &T {
        &self.0
    }
}

impl Confidential<String> {
    /// Reads an adapter's fixed environment variable name at runtime only. Errors
    /// never carry the key, variable value, or the OS error containing its bytes.
    pub fn from_env(name: &'static str) -> Result<Self, RuntimeSecretError> {
        let value = std::env::var(name).map_err(|_| RuntimeSecretError)?;
        if value.trim().is_empty() {
            return Err(RuntimeSecretError);
        }
        Ok(Self(value))
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct RuntimeSecretError;

impl fmt::Display for RuntimeSecretError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("provider credential unavailable")
    }
}
impl std::error::Error for RuntimeSecretError {}

impl<T> fmt::Display for Confidential<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[REDACTED]")
    }
}
impl<T> fmt::Debug for Confidential<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}
