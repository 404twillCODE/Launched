//! What one catalogue knows about one game: image addresses per slot, best first, and
//! text details.

use crate::model::{Details, Slot};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Found {
    pub cover: Vec<String>,
    pub background: Vec<String>,
    pub logo: Vec<String>,
    pub details: Option<Details>,
}

impl Found {
    pub fn urls(&self, slot: Slot) -> &[String] {
        match slot {
            Slot::Cover => &self.cover,
            Slot::Background => &self.background,
            Slot::Logo => &self.logo,
            Slot::Icon => &[],
        }
    }
}

/// Keeps an https URL and makes a protocol-relative one (`//host/...`) absolute.
pub fn https(url: &str) -> Option<String> {
    let url = url.trim();
    let url = if let Some(rest) = url.strip_prefix("//") {
        format!("https://{rest}")
    } else {
        url.to_string()
    };
    (url.starts_with("https://") && crate::http::allowed_host(&url.replace(' ', "%20")).is_some())
        .then(|| url.replace(' ', "%20"))
}
