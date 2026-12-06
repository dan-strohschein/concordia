//! The providers a project can use.

use std::sync::Arc;

use crate::provider::ContentProvider;

/// Providers by id, in registration order.
#[derive(Clone, Default)]
pub struct ProviderRegistry {
    providers: Vec<Arc<dyn ContentProvider>>,
}

impl std::fmt::Debug for ProviderRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let ids: Vec<&str> = self.providers.iter().map(|p| p.id()).collect();
        f.debug_struct("ProviderRegistry")
            .field("providers", &ids)
            .finish()
    }
}

impl ProviderRegistry {
    /// The procedural providers every project has.
    pub fn procedural() -> Self {
        Self::default()
            .with(Arc::new(crate::mesh::MeshProvider))
            .with(Arc::new(crate::sfx::SfxProvider))
            .with(Arc::new(crate::music::MusicProvider))
            .with(Arc::new(crate::texture::TextureProvider))
    }

    /// Adds a provider (a later one with the same id replaces it).
    pub fn with(mut self, provider: Arc<dyn ContentProvider>) -> Self {
        self.providers.retain(|p| p.id() != provider.id());
        self.providers.push(provider);
        self
    }

    /// Removes provider `id` (a disabled plugin's); unchanged when it isn't registered.
    #[must_use]
    pub fn without(mut self, id: &str) -> Self {
        self.providers.retain(|p| p.id() != id);
        self
    }

    /// Removes this provider instance (a linked plugin's); unchanged when it isn't registered.
    #[must_use]
    pub fn without_instance(mut self, provider: &Arc<dyn ContentProvider>) -> Self {
        self.providers.retain(|p| !Arc::ptr_eq(p, provider));
        self
    }

    /// The provider `id`.
    pub fn get(&self, id: &str) -> Option<&Arc<dyn ContentProvider>> {
        self.providers.iter().find(|p| p.id() == id)
    }

    /// Every provider.
    pub fn iter(&self) -> impl Iterator<Item = &Arc<dyn ContentProvider>> {
        self.providers.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_removes_only_the_named_provider() {
        let registry = ProviderRegistry::procedural().without("sfx");
        assert!(registry.get("sfx").is_none());
        assert!(registry.get("mesh").is_some());
        let registry = registry.without("nope");
        let ids: Vec<&str> = registry.iter().map(|p| p.id()).collect();
        assert_eq!(ids, ["mesh", "music", "texture"]);
    }

    #[test]
    fn without_instance_removes_only_that_provider() {
        let shadow: Arc<dyn ContentProvider> = Arc::new(crate::sfx::SfxProvider);
        let registry = ProviderRegistry::procedural().with(Arc::clone(&shadow));
        let other: Arc<dyn ContentProvider> = Arc::new(crate::sfx::SfxProvider);
        let kept = registry.clone().without_instance(&other);
        assert!(Arc::ptr_eq(kept.get("sfx").unwrap(), &shadow));
        let registry = registry.without_instance(&shadow);
        assert!(registry.get("sfx").is_none());
        let ids: Vec<&str> = registry.iter().map(|p| p.id()).collect();
        assert_eq!(ids, ["mesh", "music", "texture"]);
    }
}
