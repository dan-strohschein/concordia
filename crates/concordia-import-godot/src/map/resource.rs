//! A resource a node names, with its own properties: a sub-resource of its file, or the main
//! resource of another `.tres` (5.5: animation libraries, clips, tree nodes and curves).

use concordia_interchange::IxId;

use super::value::file_id;
use super::view::{MapContext, Resolved, resolve};
use crate::document::ResourceDocument;
use crate::res_path::ResPath;
use crate::text::{GodotVariant, Property, PropertyList};

/// One resource and the file it lives in.
#[derive(Clone, Copy)]
pub struct ResourceView<'a> {
    /// The file declaring it.
    pub file: &'a ResPath,
    /// That file, parsed.
    pub doc: &'a ResourceDocument,
    /// Its class (`type=`).
    pub type_name: &'a str,
    /// Its properties, in source order.
    pub properties: &'a [Property],
    /// The sub-resource id; none for a file's main resource.
    pub sub_id: Option<&'a str>,
    ctx: &'a MapContext<'a>,
}

impl std::fmt::Debug for ResourceView<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ResourceView")
            .field("file", self.file)
            .field("type_name", &self.type_name)
            .field("sub_id", &self.sub_id)
            .finish()
    }
}

impl<'a> ResourceView<'a> {
    /// The resource `resolved` names: a sub-resource as is, an external file's main resource if
    /// the file was read (`.tres` files are; models are scenes, not resources).
    pub fn of(resolved: Resolved<'a>, ctx: &'a MapContext<'a>) -> Option<Self> {
        match resolved {
            Resolved::Internal { file, resource } => {
                let doc = ctx.library.scenes.get(file)?;
                Some(Self {
                    file,
                    doc,
                    type_name: &resource.type_name,
                    properties: &resource.properties,
                    sub_id: Some(&resource.id),
                    ctx,
                })
            }
            Resolved::External { path, .. } => {
                let (file, doc) = ctx.library.scenes.get_key_value(&path)?;
                let main = doc.resource.as_ref()?;
                Some(Self {
                    file,
                    doc,
                    type_name: doc.header.resource_type.as_deref().unwrap_or("Resource"),
                    properties: &main.properties,
                    sub_id: None,
                    ctx,
                })
            }
        }
    }

    /// A stable id: `godot:res://<file>` for a main resource, `…#<sub id>` for a sub-resource.
    pub fn id(&self) -> IxId {
        match self.sub_id {
            Some(sub) => IxId::new(format!("{}#{sub}", file_id(self.file))),
            None => file_id(self.file),
        }
    }

    /// The value of `key` (the last of duplicates, as in Godot).
    pub fn get(&self, key: &str) -> Option<&'a GodotVariant> {
        self.properties.entry(key).map(|p| &p.value)
    }

    /// The resource `value` names, resolved in this resource's file.
    pub fn follow(&self, value: &GodotVariant) -> Option<ResourceView<'a>> {
        let GodotVariant::Resource(r) = value else {
            return None;
        };
        Self::of(resolve(self.doc, self.file, r, self.ctx)?, self.ctx)
    }

    /// The resource property `key` names.
    pub fn resource(&self, key: &str) -> Option<ResourceView<'a>> {
        self.follow(self.get(key)?)
    }

    /// What mappers may consult.
    pub fn ctx(&self) -> &'a MapContext<'a> {
        self.ctx
    }
}
