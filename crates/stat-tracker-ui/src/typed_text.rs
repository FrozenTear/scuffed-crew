//! [`TypedText`]: what the member typed in a Settings field, on its way
//! through [`crate::app::Message`]. One of the fields is the sync token.

/// Typed text whose `Debug` does not show it.
#[derive(Clone, PartialEq, Eq)]
pub struct TypedText(pub(crate) String);

impl std::fmt::Debug for TypedText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("[redacted]")
    }
}

impl From<String> for TypedText {
    fn from(text: String) -> Self {
        Self(text)
    }
}

impl From<&str> for TypedText {
    fn from(text: &str) -> Self {
        Self(text.to_string())
    }
}
