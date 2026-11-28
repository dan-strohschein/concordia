//! Vulkan test surfaces (M8 8.12a): an X11 window where a display exists, so the swapchain path
//! runs on drivers without `VK_EXT_headless_surface` (NVIDIA), else a headless surface (lavapipe).
//! On a desktop the windows flash in the top-left corner; run under `xvfb-run` to hide them.

use concordia_rhi::SurfaceTarget;
use concordia_rhi::conformance::TestSurface;

/// A Vulkan test surface of `width`×`height`: a small X11 window when `DISPLAY` is set (Linux and
/// the BSDs), else `SurfaceTarget::Headless`. Keep it alive while the surface exists.
pub fn vulkan_test_surface(width: u32, height: u32) -> TestSurface {
    #[cfg(all(unix, not(target_os = "macos")))]
    if std::env::var_os("DISPLAY").is_some_and(|d| !d.is_empty()) {
        match x11::window(width, height) {
            Ok(surface) => return surface,
            Err(e) => panic!("DISPLAY is set but no X11 test window: {e}"),
        }
    }
    let _ = (width, height);
    TestSurface::new(SurfaceTarget::Headless, Box::new(()))
}

#[cfg(all(unix, not(target_os = "macos")))]
mod x11 {
    use std::ptr::NonNull;
    use std::rc::Rc;

    use concordia_rhi::SurfaceTarget;
    use concordia_rhi::conformance::TestSurface;
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{
        ConfigureWindowAux, ConnectionExt, CreateWindowAux, WindowClass,
    };
    use x11rb::xcb_ffi::XCBConnection;

    /// A `width`×`height` window at the default display's top-left corner, resized on request.
    /// It is mapped and visible: NVIDIA may not hand out an unmapped window's images, and XWayland
    /// throttles a hidden window's presents to about one a second. It is override-redirect, so no
    /// window manager moves or resizes it.
    pub(super) fn window(width: u32, height: u32) -> Result<TestSurface, String> {
        let side = |v: u32| u16::try_from(v.max(1)).map_err(|_| format!("{v} is too wide"));
        let (conn, screen) = XCBConnection::connect(None).map_err(|e| e.to_string())?;
        let root = conn.setup().roots[screen].root;
        let id = conn.generate_id().map_err(|e| e.to_string())?;
        conn.create_window(
            x11rb::COPY_DEPTH_FROM_PARENT,
            id,
            root,
            0,
            0,
            side(width)?,
            side(height)?,
            0,
            WindowClass::INPUT_OUTPUT,
            0,
            &CreateWindowAux::new().override_redirect(1),
        )
        .map_err(|e| e.to_string())?;
        conn.map_window(id).map_err(|e| e.to_string())?;
        sync(&conn)?;
        let connection =
            NonNull::new(conn.get_raw_xcb_connection()).ok_or("XCB returned a null connection")?;
        let conn = Rc::new(conn);
        let resizing = conn.clone();
        Ok(TestSurface::new(
            SurfaceTarget::Xcb {
                connection,
                window: id,
            },
            Box::new(conn),
        )
        .with_resize(move |w, h| {
            let size = ConfigureWindowAux::new().width(w).height(h);
            let done = resizing
                .configure_window(id, &size)
                .map_err(|e| e.to_string())
                .and_then(|_| sync(&resizing));
            if let Err(e) = done {
                panic!("resizing the X11 test window to {w}×{h}: {e}");
            }
        }))
    }

    /// Waits until the server has applied every request sent so far.
    fn sync(conn: &XCBConnection) -> Result<(), String> {
        conn.get_input_focus()
            .map_err(|e| e.to_string())?
            .reply()
            .map(drop)
            .map_err(|e| e.to_string())
    }
}
