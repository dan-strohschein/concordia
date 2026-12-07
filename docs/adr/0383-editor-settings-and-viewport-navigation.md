# ADR-0383: Editor settings and viewport navigation
- Status: Accepted (the author's decisions, 2026-12-07)
- Date: 2026-12-07
- Amends: ADR-0043 (native viewport input: the wheel zoomed one fixed step per event)
- Builds on: ADR-0380 (Nightfall), ADR-0382 (the editor's menus)

## Context
Trying the editor by hand, the author found zoom far too sensitive and could not find how to pan or orbit. Both input paths (the page, and the macOS shell's native input) turned every scroll event into one whole zoom step: a mouse wheel sends one event per notch, but a trackpad sends dozens per swipe. Orbit and pan exist (middle-drag; Alt+left-drag stands in for the middle button) but need a middle button or a modifier, nothing on screen names them, and a trackpad can only zoom. There is no way to fly through a scene.

## Decision
1. **Editor settings.** Editor → Settings… opens a dialog of per-user editor settings, kept in the page's local storage like the sound settings. Its Viewport section holds zoom, orbit and pan sensitivity (0.1–5, default 1), invert zoom, what a trackpad swipe does, and fly speed. The page sends the navigation settings to the desktop shell, whose native input applies them too.
2. **Zoom follows the scroll.** A zoom step is 100 pixels of scrolling (or one wheel notch) at sensitivity 1, so a trackpad swipe zooms as far as it moves rather than one step per event.
3. **Trackpad (the author's choice):** a two-finger swipe pans the view, pinch zooms. The swipe's action is a setting (pan, zoom or orbit). A mouse wheel always zooms.
4. **Mouse:** middle-drag orbits, Shift+middle-drag pans; Alt+left-drag stands in for the middle button.
5. **Fly:** holding the right button looks around from the camera; W/A/S/D move, Q/E go down and up, Shift moves faster. `viewport.navigate` gains `look` and `fly`.
6. **Help → Viewport Controls** lists every control.

## Consequences
- Settings live per user and per machine (local storage), not in the project.
- Sensitivity scales the editor's input before it reaches `viewport.navigate`, so agents' camera calls are unchanged; only fly adds parameters.
