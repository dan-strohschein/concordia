//! The procedural providers every project has.

use std::sync::Arc;

use concordia_gen_api::ProviderRegistry;

/// A registry with the procedural providers: meshes, sound effects, music and textures.
pub fn procedural() -> ProviderRegistry {
    ProviderRegistry::default()
        .with(Arc::new(crate::mesh::MeshProvider))
        .with(Arc::new(crate::sfx::SfxProvider))
        .with(Arc::new(crate::music::MusicProvider))
        .with(Arc::new(crate::texture::TextureProvider))
}

#[cfg(test)]
mod tests {
    use concordia_gen_api::ContentProvider;

    use super::*;

    #[test]
    fn without_removes_only_the_named_provider() {
        let registry = procedural().without("sfx");
        assert!(registry.get("sfx").is_none());
        assert!(registry.get("mesh").is_some());
        let registry = registry.without("nope");
        let ids: Vec<&str> = registry.iter().map(|p| p.id()).collect();
        assert_eq!(ids, ["mesh", "music", "texture"]);
    }

    #[test]
    fn without_instance_removes_only_that_provider() {
        let shadow: Arc<dyn ContentProvider> = Arc::new(crate::sfx::SfxProvider);
        let registry = procedural().with(Arc::clone(&shadow));
        let other: Arc<dyn ContentProvider> = Arc::new(crate::sfx::SfxProvider);
        let kept = registry.clone().without_instance(&other);
        assert!(Arc::ptr_eq(kept.get("sfx").unwrap(), &shadow));
        let registry = registry.without_instance(&shadow);
        assert!(registry.get("sfx").is_none());
        let ids: Vec<&str> = registry.iter().map(|p| p.id()).collect();
        assert_eq!(ids, ["mesh", "music", "texture"]);
    }
}
