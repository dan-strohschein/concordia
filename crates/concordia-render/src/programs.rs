//! Materials fitted to the closure budget and compiled into programs at upload (ADR-0068), kept
//! until the material or the budget changes; downgrades are logged when made.

use std::collections::BTreeMap;

use concordia_assets::{AssetRef, Material};
use concordia_material::{ClosureBudget, ClosureReport, MaterialProgram, fit_budget};

use crate::RenderError;
use crate::frame::push_rows_u32;
use crate::material_rows::{Row, material_rows};
use crate::shape::ProgramShape;

/// A material as authored, the program the GPU runs for it, and what fitting it did.
pub(crate) struct Fitted {
    source: Material,
    pub(crate) program: MaterialProgram,
    pub(crate) material: Material,
    report: ClosureReport,
    /// The pipeline shape it draws with (`None`: the base shader).
    pub(crate) shape: Option<ProgramShape>,
}

/// The budget in effect and every material fitted to it.
pub(crate) struct Programs {
    platform: ClosureBudget,
    budget: ClosureBudget,
    fitted: BTreeMap<AssetRef, Fitted>,
    /// This frame's downgraded materials.
    reports: Vec<(AssetRef, ClosureReport)>,
}

impl Programs {
    /// Programs fitted to `platform`'s budget until a project lowers it.
    pub(crate) fn new(platform: ClosureBudget) -> Self {
        Self {
            platform,
            budget: platform,
            fitted: BTreeMap::new(),
            reports: Vec::new(),
        }
    }

    pub(crate) fn budget(&self) -> ClosureBudget {
        self.budget
    }

    /// Applies a project's budget (only lowering the platform's); refits everything on change.
    pub(crate) fn set_project_budget(&mut self, project: Option<ClosureBudget>) -> ClosureBudget {
        if let Some(p) = project.filter(|p| *p > self.platform) {
            tracing::warn!(target: "concordia::render", project = p.get(), platform = self.platform.get(), "the project's closure budget is above the platform's; using the platform's");
        }
        let budget = crate::budget::effective_closure_budget(self.platform, project);
        if budget != self.budget {
            self.budget = budget;
            self.fitted.clear();
        }
        budget
    }

    /// Fits this frame's materials (reusing unchanged ones) and records which were downgraded.
    pub(crate) fn fit(
        &mut self,
        materials: &BTreeMap<AssetRef, Material>,
    ) -> Result<(), RenderError> {
        self.reports.clear();
        for (reference, material) in materials {
            let fresh = self
                .fitted
                .get(reference)
                .is_none_or(|f| f.source != *material);
            if fresh {
                let fitted = fit(reference, material, self.budget)?;
                self.fitted.insert(reference.clone(), fitted);
            }
            let report = &self.fitted[reference].report;
            if report.downgraded() {
                self.reports.push((reference.clone(), report.clone()));
            }
        }
        Ok(())
    }

    /// The shape a fitted material draws with (`None` for one-slab programs or unknown materials).
    pub(crate) fn shape(&self, reference: &AssetRef) -> Option<&ProgramShape> {
        self.fitted.get(reference)?.shape.as_ref()
    }

    /// Whether a caster of `reference` casts a shadow that changes every frame though it is still:
    /// its shader graph's mask, tint or World Position Offset reads the time or the camera
    /// (ADR-0386, M21 21.13).
    pub(crate) fn redrawn_every_frame(&self, reference: &AssetRef) -> bool {
        let Some(f) = self.fitted.get(reference) else {
            return false;
        };
        crate::shadow_layer::CasterKind::of_material(&f.material)
            .and_then(|k| k.mask_pass(true))
            .zip(f.shape.as_ref())
            .and_then(|(pass, shape)| shape.pass(pass.drives()))
            .is_some_and(|s| s.per_frame())
    }

    /// `reference`'s fitted program (M21 21.17: fog volumes read their slab's undriven values).
    pub(crate) fn program(&self, reference: &AssetRef) -> Option<&MaterialProgram> {
        self.fitted.get(reference).map(|f| &f.program)
    }

    /// Where `reference` runs when it is a post-process material (M21 21.86).
    pub(crate) fn blendable_location(
        &self,
        reference: &AssetRef,
    ) -> concordia_assets::BlendableLocation {
        self.fitted
            .get(reference)
            .map(|f| f.material.blendable_location)
            .unwrap_or_default()
    }

    /// `reference`'s compiled shader graph, if it has one.
    pub(crate) fn shader(
        &self,
        reference: &AssetRef,
    ) -> Option<&concordia_material_graph::ShaderProgram> {
        self.fitted.get(reference)?.program.shader()
    }

    /// `reference`'s shader graph when it reads per-instance data (M21 21.10; `None` otherwise).
    pub(crate) fn per_instance(
        &self,
        reference: &AssetRef,
    ) -> Option<&concordia_material_graph::ShaderProgram> {
        self.shader(reference).filter(|s| s.reads_instance())
    }

    /// What `reference` reads of the scene behind it (M21 21.15). Only translucent materials
    /// read it: validation refuses an opaque or masked reader, and the frame gives one nothing.
    pub(crate) fn scene_reads(&self, reference: &AssetRef) -> concordia_material_graph::SceneReads {
        self.fitted
            .get(reference)
            .filter(|f| f.material.alpha_mode.is_translucent())
            .and_then(|f| f.program.shader())
            .map(concordia_material_graph::ShaderProgram::scene_reads)
            .unwrap_or_default()
    }

    /// How far `reference`'s World Position Offset may move a vertex (`None`: none; M21 21.13).
    pub(crate) fn displacement(&self, reference: &AssetRef) -> Option<f32> {
        self.fitted.get(reference)?.program.displacement()
    }

    /// How far `reference`'s World Position Offset may move a vertex of an instance whose
    /// largest axis scale is `scale`, of a mesh of `radius`, in world units (M21 21.84).
    pub(crate) fn offset_reach(
        &self,
        reference: &AssetRef,
        scale: f32,
        radius: f32,
    ) -> Option<f32> {
        self.fitted
            .get(reference)?
            .program
            .offset_reach(scale, radius)
    }

    /// Whether `reference`'s graph pushes its pixels' depth (Pixel Depth Offset, M21 21.71).
    pub(crate) fn offsets_depth(&self, reference: &AssetRef) -> bool {
        self.fitted
            .get(reference)
            .is_some_and(|f| f.program.offsets_depth())
    }

    /// Whether any of `materials` offsets its vertices by something that changes every frame
    /// (the time or the camera; M21 21.13).
    pub(crate) fn sways<'a>(&self, mut materials: impl Iterator<Item = &'a AssetRef>) -> bool {
        materials.any(|r| {
            self.shape(r)
                .and_then(ProgramShape::shader)
                .and_then(crate::shape::ShaderShape::vertex)
                .is_some_and(|v| v.per_frame())
        })
    }

    /// This frame's downgraded materials.
    pub(crate) fn reports(&self) -> &[(AssetRef, ClosureReport)] {
        &self.reports
    }

    /// The material buffer for `materials` (in order) and each one's first row.
    pub(crate) fn buffer<'a>(
        &self,
        materials: impl Iterator<Item = &'a AssetRef>,
        texture: &dyn Fn(&AssetRef) -> Option<u32>,
    ) -> Result<(Vec<u8>, BTreeMap<AssetRef, u32>), RenderError> {
        let (mut bytes, mut offsets) = (Vec::new(), BTreeMap::new());
        let mut count = 0usize;
        for reference in materials {
            let f = self
                .fitted
                .get(reference)
                .ok_or_else(|| RenderError::Asset {
                    reference: reference.to_string(),
                    message: "the material was not fitted this frame".into(),
                })?;
            let rows: Vec<Row> =
                material_rows(&f.material, &f.program, texture).map_err(|message| {
                    RenderError::Asset {
                        reference: reference.to_string(),
                        message,
                    }
                })?;
            offsets.insert(reference.clone(), count as u32);
            count += rows.len();
            push_rows_u32(&mut bytes, &rows);
        }
        Ok((bytes, offsets))
    }
}

/// Fits and compiles one material, logging a downgrade.
pub(crate) fn fit(
    reference: &AssetRef,
    material: &Material,
    budget: ClosureBudget,
) -> Result<Fitted, RenderError> {
    let fail = |message: String| RenderError::Asset {
        reference: reference.to_string(),
        message,
    };
    let (fitted, report) = fit_budget(material, budget).map_err(|e| fail(e.to_string()))?;
    let program = MaterialProgram::compile(&fitted).map_err(|e| fail(e.to_string()))?;
    if report.downgraded() {
        let merges: Vec<String> = report
            .merges
            .iter()
            .map(|m| format!("{} ({} + {})", m.node, m.slabs[0], m.slabs[1]))
            .collect();
        let dropped: Vec<&str> = report
            .merges
            .iter()
            .flat_map(|m| &m.dropped)
            .map(String::as_str)
            .collect();
        tracing::info!(
            target: "concordia::render",
            material = %reference,
            closures = %format!("{} -> {}", report.before, report.after),
            budget = budget.get(),
            merged = %merges.join(", "),
            dropped = %dropped.join(", "),
            "material simplified to fit the closure budget"
        );
    }
    if report.after > usize::from(budget.get()) {
        tracing::warn!(target: "concordia::render", material = %reference, closures = report.after, budget = budget.get(), "material still exceeds the closure budget");
    }
    Ok(Fitted {
        source: material.clone(),
        shape: ProgramShape::of(&program),
        program,
        material: fitted,
        report,
    })
}
