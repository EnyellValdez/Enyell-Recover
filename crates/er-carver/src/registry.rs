use crate::formats;
use crate::signature::FileSignature;
use std::sync::Arc;

/// The set of signatures used by a scan. Plugins add formats through [`SignatureRegistry::register`].
#[derive(Clone, Default)]
pub struct SignatureRegistry {
    sigs: Vec<Arc<dyn FileSignature>>,
}

impl SignatureRegistry {
    pub fn empty() -> Self {
        Self::default()
    }

    /// All built-in signatures.
    pub fn with_builtin() -> Self {
        let mut r = Self::empty();
        for s in formats::builtin() {
            r.sigs.push(s);
        }
        r
    }

    /// Registers an additional signature. Replaces an existing one with the same id.
    pub fn register(&mut self, sig: Arc<dyn FileSignature>) {
        self.sigs.retain(|s| s.id() != sig.id());
        self.sigs.push(sig);
    }

    /// Keeps only the signatures whose id or extension is listed (case-insensitive).
    pub fn retain_ids(&mut self, wanted: &[String]) {
        self.sigs.retain(|s| {
            wanted
                .iter()
                .any(|w| w.eq_ignore_ascii_case(s.id()) || w.eq_ignore_ascii_case(s.extension()))
        });
    }

    pub fn iter(&self) -> impl Iterator<Item = &Arc<dyn FileSignature>> {
        self.sigs.iter()
    }

    pub fn len(&self) -> usize {
        self.sigs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.sigs.is_empty()
    }

    pub fn get(&self, i: usize) -> &Arc<dyn FileSignature> {
        &self.sigs[i]
    }
}
