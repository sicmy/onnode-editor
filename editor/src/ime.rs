//! The composition of Windows, which goes on by itself when only the editor has ended it.

use crate::view::CodeEditor;
use gpui::{App, Context, Entity, Window};
use gpui_component::{
    WindowExt as _,
    input::{AnyInputState, InputState},
};

/// The window whose input method composes. None where there is no such thing, as in a test.
pub(crate) type Handle = Option<isize>;

pub(crate) fn handle(window: &Window) -> Handle {
    #[cfg(all(windows, not(test)))]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        if let Ok(handle) = HasWindowHandle::window_handle(window)
            && let RawWindowHandle::Win32(handle) = handle.as_raw()
        {
            return Some(handle.hwnd.get());
        }
    }
    let _ = window;
    None
}

/// Lets the input method forget its letter. The editor has taken or dropped it already, and the finished letter that Windows would send later
/// would come in a second time. `input.rs` keeps away what Windows still says about it.
pub(crate) fn forget(handle: Handle, window: &mut Window, cx: &mut Context<CodeEditor>) {
    // Windows answers with messages to the window before the call returns. A task runs when GPUI is free to take them.
    cx.spawn_in(window, async move |_, cx| {
        // Drawing the field would make it writable again. The next frame comes after this, but a test draws after every update.
        let held = cx.update(|window, cx| {
            let held = hold(window, cx);
            #[cfg(test)]
            answer(window, cx);
            held
        });
        #[cfg(windows)]
        if let Some(window) = handle {
            cancel(window);
        }
        #[cfg(not(windows))]
        let _ = handle;
        if let Ok(Some(field)) = held {
            field.update(cx, |field, cx| field.set_readonly(false, cx));
        }
    })
    .detach();
}

/// A field of the library takes the empty text that Windows sends for a cancelled letter for a deletion of what is selected in it, and the field of
/// a search looks for what it shows from then on, which is without the line breaks of what it was given. So it takes nothing until Windows has
/// answered.
fn hold(window: &mut Window, cx: &mut App) -> Option<Entity<InputState>> {
    let Some(AnyInputState::Input(field)) = window.focused_input(cx) else {
        return None;
    };
    if field.read(cx).is_composing() || !field.read(cx).is_editable() {
        return None;
    }
    field.update(cx, |field, cx| field.set_readonly(true, cx));
    Some(field)
}

#[cfg(windows)]
fn cancel(window: isize) {
    use windows_sys::Win32::UI::Input::Ime::{
        CPS_CANCEL, ImmGetContext, ImmNotifyIME, ImmReleaseContext, NI_COMPOSITIONSTR,
    };
    unsafe {
        let window = window as windows_sys::Win32::Foundation::HWND;
        let context = ImmGetContext(window);
        if !context.is_null() {
            ImmNotifyIME(context, NI_COMPOSITIONSTR, CPS_CANCEL, 0);
            ImmReleaseContext(window, context);
        }
    }
}

/// What Windows says to whoever has the focus. Tests have no input method.
#[cfg(test)]
fn answer(window: &mut Window, cx: &mut App) {
    use gpui::EntityInputHandler as _;
    if let Some(AnyInputState::Input(field)) = window.focused_input(cx) {
        field.update(cx, |field, cx| {
            field.replace_text_in_range(None, "", window, cx)
        });
    }
}
