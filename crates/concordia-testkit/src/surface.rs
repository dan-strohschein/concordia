//! Vulkan test surfaces (M8 8.12a): an X11 window where a display exists, so the swapchain path
//! runs on drivers without `VK_EXT_headless_surface` (NVIDIA), else a headless surface (lavapipe).
//! On Windows it is a Win32 window (its loader offers no headless surface).
//! On a desktop the windows flash in the top-left corner; run under `xvfb-run` to hide them.

use concordia_rhi::conformance::TestSurface;

/// A Vulkan test surface of `width`×`height`: a small X11 window when `DISPLAY` is set (Linux and
/// the BSDs), a Win32 window on Windows, else `SurfaceTarget::Headless`. Keep it alive while the surface exists.
pub fn vulkan_test_surface(width: u32, height: u32) -> TestSurface {
    #[cfg(all(unix, not(target_os = "macos")))]
    if std::env::var_os("DISPLAY").is_some_and(|d| !d.is_empty()) {
        match x11::window(width, height) {
            Ok(surface) => return surface,
            Err(e) => panic!("DISPLAY is set but no X11 test window: {e}"),
        }
    }
    #[cfg(windows)]
    return win32::window(width, height).unwrap_or_else(|e| panic!("no Win32 test window: {e}"));
    #[cfg(not(windows))]
    {
        let _ = (width, height);
        TestSurface::new(concordia_rhi::SurfaceTarget::Headless, Box::new(()))
    }
}

#[cfg(windows)]
mod win32 {
    use std::ffi::c_void;
    use std::ptr::{NonNull, null, null_mut};
    use std::rc::Rc;

    use concordia_rhi::SurfaceTarget;
    use concordia_rhi::conformance::TestSurface;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER, SetWindowPos,
        WS_EX_NOACTIVATE, WS_POPUP, WS_VISIBLE,
    };

    /// An `HWND`, destroyed with its last owner (on the thread that made it).
    struct Window(NonNull<c_void>);

    impl Drop for Window {
        fn drop(&mut self) {
            // SAFETY: the window was made by `window` and is destroyed once.
            unsafe { DestroyWindow(self.0.as_ptr()) };
        }
    }

    /// A borderless `width`x`height` window at the screen's top-left corner, resized on request;
    /// its client area is the whole window. It uses the system's `Static` class.
    pub(super) fn window(width: u32, height: u32) -> Result<TestSurface, String> {
        let class: Vec<u16> = "Static\0".encode_utf16().collect();
        let (w, h) = (side(width)?, side(height)?);
        // SAFETY: plain Win32 calls with a null-terminated class name; both results are checked.
        let (hinstance, hwnd) = unsafe {
            let hinstance = GetModuleHandleW(null());
            let hwnd = CreateWindowExW(
                WS_EX_NOACTIVATE,
                class.as_ptr(),
                null(),
                WS_POPUP | WS_VISIBLE,
                0,
                0,
                w,
                h,
                null_mut(),
                null_mut(),
                hinstance,
                null(),
            );
            (hinstance, hwnd)
        };
        let hwnd = NonNull::new(hwnd).ok_or_else(|| std::io::Error::last_os_error().to_string())?;
        let hinstance = NonNull::new(hinstance).ok_or("this process has no module handle")?;
        let owner = Rc::new(Window(hwnd));
        let resizing = owner.clone();
        Ok(
            TestSurface::new(SurfaceTarget::Win32 { hinstance, hwnd }, Box::new(owner))
                .with_resize(move |w, h| {
                    if let Err(e) = resize(&resizing, w, h) {
                        panic!("resizing the Win32 test window to {w}x{h}: {e}");
                    }
                }),
        )
    }

    fn side(v: u32) -> Result<i32, String> {
        i32::try_from(v.max(1)).map_err(|_| format!("{v} is too wide"))
    }

    fn resize(window: &Window, width: u32, height: u32) -> Result<(), String> {
        let flags = SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE;
        let (w, h) = (side(width)?, side(height)?);
        // SAFETY: the window is alive while `window` is.
        let done = unsafe { SetWindowPos(window.0.as_ptr(), null_mut(), 0, 0, w, h, flags) };
        match done {
            0 => Err(std::io::Error::last_os_error().to_string()),
            _ => Ok(()),
        }
    }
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
