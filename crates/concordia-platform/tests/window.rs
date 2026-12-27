//! Window description and winit key mapping (M1 phase 1.1).

use std::num::NonZeroU32;

use concordia_input::{KeyCode, MouseButton};
use concordia_platform::{WindowDesc, key_from_winit, mouse_button_from_winit};
use concordia_scene::{read_document, write_document};

#[test]
fn window_desc_round_trips_through_reflect() {
    let desc = WindowDesc {
        title: "Stack".into(),
        width: NonZeroU32::new(1280).unwrap(),
        height: NonZeroU32::new(720).unwrap(),
        resizable: true,
        fullscreen: true,
    };
    let text = write_document(&desc).unwrap();
    assert_eq!(read_document::<WindowDesc>(&text).unwrap(), desc);
}

#[test]
fn window_desc_rejects_zero_size() {
    let text = r#"WindowDesc(title: "x", width: 0, height: 720, resizable: true)"#;
    assert!(read_document::<WindowDesc>(text).is_err());
}

#[test]
fn winit_keys_and_buttons_map_to_engine_vocabulary() {
    use winit::event::MouseButton as W;
    use winit::keyboard::KeyCode as K;
    assert_eq!(key_from_winit(K::KeyW), Some(KeyCode::W));
    assert_eq!(key_from_winit(K::Digit7), Some(KeyCode::Digit7));
    assert_eq!(key_from_winit(K::ShiftLeft), Some(KeyCode::ShiftLeft));
    assert_eq!(key_from_winit(K::ArrowUp), Some(KeyCode::ArrowUp));
    assert_eq!(key_from_winit(K::F12), Some(KeyCode::F12));
    assert_eq!(key_from_winit(K::NumLock), None);
    assert_eq!(mouse_button_from_winit(W::Left), Some(MouseButton::Left));
    assert_eq!(mouse_button_from_winit(W::Other(9)), None);
}

/// The navigation keys the UI's page and (2.7b.3) text-editing actions use, and (M21 21.77) the
/// bracket, backslash and keypad Enter keys.
#[test]
fn winit_navigation_keys_map_to_engine_keys() {
    use winit::keyboard::KeyCode as K;
    for (winit, engine) in [
        (K::PageUp, KeyCode::PageUp),
        (K::PageDown, KeyCode::PageDown),
        (K::Home, KeyCode::Home),
        (K::End, KeyCode::End),
        (K::BracketLeft, KeyCode::BracketLeft),
        (K::BracketRight, KeyCode::BracketRight),
        (K::Backslash, KeyCode::Backslash),
        (K::NumpadEnter, KeyCode::NumpadEnter),
    ] {
        assert_eq!(key_from_winit(winit), Some(engine), "{winit:?}");
    }
}

/// The UI's cursor hints map to winit's cursors.
#[test]
fn cursor_icons_map_to_winit() {
    use concordia_platform::{CursorIcon, cursor_to_winit};
    use winit::window::CursorIcon as W;
    assert_eq!(cursor_to_winit(CursorIcon::Arrow), W::Default);
    assert_eq!(cursor_to_winit(CursorIcon::Pointer), W::Pointer);
    assert_eq!(cursor_to_winit(CursorIcon::Text), W::Text);
    assert_eq!(CursorIcon::default(), CursorIcon::Arrow);
}

/// Key presses become typed text (2.7b.3): editing keys are `Edit` commands (Shift selects),
/// Ctrl or Cmd with A, C, X or V select all, copy, cut and paste, and other keys insert the
/// text the OS produced, control characters dropped.
#[test]
fn key_presses_become_typed_text() {
    use concordia_input::{EditKey, TextInput};
    use concordia_platform::{Modifiers, text_from_key};
    let none = Modifiers::default();
    let shift = Modifiers {
        shift: true,
        command: false,
    };
    let cmd = Modifiers {
        shift: false,
        command: true,
    };
    let edit = |key, select| Some(TextInput::Edit { key, select });
    assert_eq!(
        text_from_key(KeyCode::ArrowLeft, None, none),
        edit(EditKey::Left, false)
    );
    assert_eq!(
        text_from_key(KeyCode::End, None, shift),
        edit(EditKey::End, true)
    );
    assert_eq!(
        text_from_key(KeyCode::Backspace, Some("\u{8}"), none),
        edit(EditKey::Backspace, false)
    );
    assert_eq!(
        text_from_key(KeyCode::Enter, Some("\r"), none),
        edit(EditKey::Enter, false)
    );
    for (key, want) in [
        (KeyCode::A, EditKey::SelectAll),
        (KeyCode::C, EditKey::Copy),
        (KeyCode::X, EditKey::Cut),
        (KeyCode::V, EditKey::Paste),
    ] {
        assert_eq!(text_from_key(key, Some("c"), cmd), edit(want, false));
    }
    assert_eq!(
        text_from_key(KeyCode::A, Some("A"), shift),
        Some(TextInput::Insert("A".into()))
    );
    assert_eq!(text_from_key(KeyCode::Escape, Some("\u{1b}"), none), None);
    assert_eq!(text_from_key(KeyCode::F1, None, none), None);
}

/// Window handles become native views for the GPU surface: AppKit on macOS, Xlib, XCB and
/// Wayland on Linux (M4 4.1v(b)), Win32 on Windows (M19 19.7); others (or missing displays) have
/// none.
#[test]
fn window_handles_become_native_views_per_platform() {
    use concordia_platform::NativeView;
    use std::ffi::c_void;
    use std::num::{NonZeroIsize, NonZeroU32};
    use std::ptr::NonNull;
    use winit::raw_window_handle as rwh;
    let a = NonNull::<c_void>::dangling();
    let b = NonNull::new(8usize as *mut c_void).unwrap();
    let view = |w, d| NativeView::from_raw(w, d);
    assert_eq!(
        view(
            rwh::RawWindowHandle::AppKit(rwh::AppKitWindowHandle::new(a)),
            rwh::RawDisplayHandle::AppKit(rwh::AppKitDisplayHandle::new()),
        ),
        Some(NativeView::AppKit(a))
    );
    assert_eq!(
        view(
            rwh::RawWindowHandle::Xlib(rwh::XlibWindowHandle::new(42)),
            rwh::RawDisplayHandle::Xlib(rwh::XlibDisplayHandle::new(Some(b), 0)),
        ),
        Some(NativeView::Xlib {
            display: b,
            window: 42
        })
    );
    assert_eq!(
        view(
            rwh::RawWindowHandle::Xcb(rwh::XcbWindowHandle::new(NonZeroU32::new(7).unwrap())),
            rwh::RawDisplayHandle::Xcb(rwh::XcbDisplayHandle::new(Some(b), 0)),
        ),
        Some(NativeView::Xcb {
            connection: b,
            window: 7
        })
    );
    assert_eq!(
        view(
            rwh::RawWindowHandle::Wayland(rwh::WaylandWindowHandle::new(a)),
            rwh::RawDisplayHandle::Wayland(rwh::WaylandDisplayHandle::new(b)),
        ),
        Some(NativeView::Wayland {
            display: b,
            surface: a
        })
    );
    assert_eq!(
        view(
            rwh::RawWindowHandle::Xlib(rwh::XlibWindowHandle::new(42)),
            rwh::RawDisplayHandle::Xlib(rwh::XlibDisplayHandle::new(None, 0)),
        ),
        None,
        "an Xlib window without its display can't make a surface"
    );
    assert_eq!(
        view(
            rwh::RawWindowHandle::Xlib(rwh::XlibWindowHandle::new(42)),
            rwh::RawDisplayHandle::Wayland(rwh::WaylandDisplayHandle::new(b)),
        ),
        None,
        "mismatched window and display"
    );
    let mut win32 = rwh::Win32WindowHandle::new(NonZeroIsize::new(16).unwrap());
    assert_eq!(
        view(
            rwh::RawWindowHandle::Win32(win32),
            rwh::RawDisplayHandle::Windows(rwh::WindowsDisplayHandle::new()),
        ),
        None,
        "a Win32 window without its HINSTANCE can't make a surface"
    );
    win32.hinstance = NonZeroIsize::new(8);
    assert_eq!(
        view(
            rwh::RawWindowHandle::Win32(win32),
            rwh::RawDisplayHandle::Windows(rwh::WindowsDisplayHandle::new()),
        ),
        Some(NativeView::Win32 {
            hinstance: b,
            hwnd: NonNull::new(16usize as *mut c_void).unwrap()
        })
    );
}
