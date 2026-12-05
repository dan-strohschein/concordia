//! Raw FFI to vendored xatlas (jpcy/xatlas, MIT; built twice with `cc`, multi- and
//! single-threaded) with its transcendental maths and `qsort` routed through Rust, and a
//! checked wrapper, [`safe`]. M15 spike 15.0b: measurement only, not production code.

mod error;
mod libm_shim;
pub mod safe;

pub use error::XatlasError;

/// The raw C API (hand-written; checked against the header's hash and the compiler's sizes).
#[allow(non_camel_case_types, non_snake_case, missing_docs)]
pub mod ffi {
    include!("bindings.rs");

    macro_rules! variant {
        ($module:ident, $create:literal, $destroy:literal, $add:literal, $generate:literal,
         $chart_init:literal, $pack_init:literal, $decl_init:literal, $print:literal) => {
            /// One compiled copy of xatlas's C API.
            pub mod $module {
                use super::*;
                unsafe extern "C" {
                    #[link_name = $create]
                    pub fn create() -> *mut xatlasAtlas;
                    #[link_name = $destroy]
                    pub fn destroy(atlas: *mut xatlasAtlas);
                    #[link_name = $add]
                    pub fn add_mesh(
                        atlas: *mut xatlasAtlas,
                        decl: *const xatlasMeshDecl,
                        mesh_count_hint: u32,
                    ) -> xatlasAddMeshError;
                    #[link_name = $generate]
                    pub fn generate(
                        atlas: *mut xatlasAtlas,
                        chart: *const xatlasChartOptions,
                        pack: *const xatlasPackOptions,
                    );
                    #[link_name = $chart_init]
                    pub fn chart_options_init(options: *mut xatlasChartOptions);
                    #[link_name = $pack_init]
                    pub fn pack_options_init(options: *mut xatlasPackOptions);
                    #[link_name = $decl_init]
                    pub fn mesh_decl_init(decl: *mut xatlasMeshDecl);
                    #[link_name = $print]
                    pub fn set_print(print: xatlasPrintFunc, verbose: bool);
                }
            }
        };
    }

    variant!(
        mt,
        "xatlasCreate",
        "xatlasDestroy",
        "xatlasAddMesh",
        "xatlasGenerate",
        "xatlasChartOptionsInit",
        "xatlasPackOptionsInit",
        "xatlasMeshDeclInit",
        "xatlasSetPrint"
    );
    variant!(
        st,
        "xatlasStCreate",
        "xatlasStDestroy",
        "xatlasStAddMesh",
        "xatlasStGenerate",
        "xatlasStChartOptionsInit",
        "xatlasStPackOptionsInit",
        "xatlasStMeshDeclInit",
        "xatlasStSetPrint"
    );

    unsafe extern "C" {
        /// Sets the thread count xatlas sees as `std::thread::hardware_concurrency()`.
        pub fn cm_xa_set_threads(threads: u32);
        /// The C++ compiler's size of struct `which` (0 chart .. 6 pack options; 0 if unknown).
        pub fn cm_xa_struct_size(which: u32) -> usize;
    }
}

/// The vendored xatlas commit.
pub const XATLAS_COMMIT: &str = "f700c7790aaa030e794b52ba7791a05c085faf0c";
