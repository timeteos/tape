//! The primary selection of Linux and FreeBSD (X11 and Wayland): selected
//! text is pasted with a middle click. Elsewhere there is none, and these do
//! nothing.

use gpui::App;

/// Makes `text` the primary selection.
pub(crate) fn write(text: &str, cx: &App) {
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    cx.write_to_primary(gpui::ClipboardItem::new_string(text.to_owned()));
    #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
    let _ = (text, cx);
}

/// The primary selection's text, if any.
pub(crate) fn read(cx: &App) -> Option<String> {
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    return cx.read_from_primary().and_then(|item| item.text());
    #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
    {
        let _ = cx;
        None
    }
}
