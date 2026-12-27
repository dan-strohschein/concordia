//! The play-time shader inventory (M19 19.2): the roots that name a game's compile requests and
//! every request its modules can make, for the cook and the player's precompiled compiler.

use std::path::Path;

use concordia_render::{ClosureBudget, RenderError};
use concordia_shaders::{CompileRequest, ShaderError, ShaderRoots, Target};

pub use concordia_render::inventory::{ReachedEffect, ReachedMaterial, reached_from, reached_with};

/// The roots of every request the play-time modules make in a project whose DDC is `ddc`: the
/// renderer's and cloth's.
pub fn shader_roots(ddc: &Path) -> Result<ShaderRoots, ShaderError> {
    concordia_render::inventory::shader_roots(ddc)?
        .with("cloth", concordia_cloth::gpu::shader_dir())
}

/// Every request a game can make for `target` (the one list the cook compiles): the renderer's
/// fixed list, each reached material's under `budget` (the project's effective closure budget)
/// and each distinct emitter stack's, then cloth's kernels. Generated sources are written to
/// `ddc`.
pub fn shader_requests(
    target: Target,
    ddc: &Path,
    budget: ClosureBudget,
    reach: (&[ReachedMaterial], &[ReachedEffect]),
) -> Result<Vec<CompileRequest>, RenderError> {
    let mut out = concordia_render::inventory::requests(target, ddc, budget, reach)?;
    out.extend(concordia_cloth::shader_requests(target));
    Ok(out)
}

/// The closure budget a game's materials are fitted under: the project's when lower than the
/// platform's (8 on Metal and Vulkan alike, so the cook needs no device).
pub fn effective_closure_budget(project: Option<ClosureBudget>) -> ClosureBudget {
    let platform = ClosureBudget::new(ClosureBudget::MAX)
        .unwrap_or_else(|_| unreachable!("MAX is a valid budget"));
    concordia_render::effective_closure_budget(platform, project)
}
