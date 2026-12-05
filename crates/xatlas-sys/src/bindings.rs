// Hand-written mirror of xatlas_c.h (jpcy/xatlas f700c779); `extern` blocks are generated per
// variant by `lib.rs` (`xatlas*` multi-threaded, `xatlasSt*` single-threaded).
// header blake3: 3668c3e75fd7976b52f01daafaf7b1767f63c2ee88fd0f211f476675f88ca090

use std::os::raw::{c_char, c_int, c_void};

/// `xatlasChartType`.
pub type xatlasChartType = c_int;
/// `xatlasIndexFormat`.
pub type xatlasIndexFormat = c_int;
/// `XATLAS_INDEX_FORMAT_UINT32`.
pub const XATLAS_INDEX_FORMAT_UINT32: xatlasIndexFormat = 1;
/// `xatlasAddMeshError`.
pub type xatlasAddMeshError = c_int;
/// `XATLAS_ADD_MESH_ERROR_SUCCESS`.
pub const XATLAS_ADD_MESH_ERROR_SUCCESS: xatlasAddMeshError = 0;
/// `xatlasProgressCategory`.
pub type xatlasProgressCategory = c_int;

/// `xatlasChart`.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct xatlasChart {
    pub faceArray: *mut u32,
    pub atlasIndex: u32,
    pub faceCount: u32,
    pub type_: xatlasChartType,
    pub material: u32,
}

/// `xatlasVertex`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct xatlasVertex {
    pub atlasIndex: i32,
    pub chartIndex: i32,
    pub uv: [f32; 2],
    pub xref: u32,
}

/// `xatlasMesh`.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct xatlasMesh {
    pub chartArray: *mut xatlasChart,
    pub indexArray: *mut u32,
    pub vertexArray: *mut xatlasVertex,
    pub chartCount: u32,
    pub indexCount: u32,
    pub vertexCount: u32,
}

/// `xatlasAtlas`.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct xatlasAtlas {
    pub image: *mut u32,
    pub meshes: *mut xatlasMesh,
    pub utilization: *mut f32,
    pub width: u32,
    pub height: u32,
    pub atlasCount: u32,
    pub chartCount: u32,
    pub meshCount: u32,
    pub texelsPerUnit: f32,
}

/// `xatlasMeshDecl`.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct xatlasMeshDecl {
    pub vertexPositionData: *const c_void,
    pub vertexNormalData: *const c_void,
    pub vertexUvData: *const c_void,
    pub indexData: *const c_void,
    pub faceIgnoreData: *const bool,
    pub faceMaterialData: *const u32,
    pub faceVertexCount: *const u8,
    pub vertexCount: u32,
    pub vertexPositionStride: u32,
    pub vertexNormalStride: u32,
    pub vertexUvStride: u32,
    pub indexCount: u32,
    pub indexOffset: i32,
    pub faceCount: u32,
    pub indexFormat: xatlasIndexFormat,
    pub epsilon: f32,
}

/// `xatlasParameterizeFunc`.
pub type xatlasParameterizeFunc =
    Option<unsafe extern "C" fn(*const f32, *mut f32, u32, *const u32, u32)>;

/// `xatlasChartOptions`.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct xatlasChartOptions {
    pub paramFunc: xatlasParameterizeFunc,
    pub maxChartArea: f32,
    pub maxBoundaryLength: f32,
    pub normalDeviationWeight: f32,
    pub roundnessWeight: f32,
    pub straightnessWeight: f32,
    pub normalSeamWeight: f32,
    pub textureSeamWeight: f32,
    pub maxCost: f32,
    pub maxIterations: u32,
    pub useInputMeshUvs: bool,
    pub fixWinding: bool,
}

/// `xatlasPackOptions`.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct xatlasPackOptions {
    pub maxChartSize: u32,
    pub padding: u32,
    pub texelsPerUnit: f32,
    pub resolution: u32,
    pub bilinear: bool,
    pub blockAlign: bool,
    pub bruteForce: bool,
    pub createImage: bool,
    pub rotateChartsToAxis: bool,
    pub rotateCharts: bool,
}

/// `xatlasPrintFunc` (variadic in C; Concordia only ever passes null).
pub type xatlasPrintFunc = Option<unsafe extern "C" fn(*const c_char, ...) -> c_int>;
