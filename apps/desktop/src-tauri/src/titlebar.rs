//! The window's title bar on Linux: GTK's own header bar in CRAM's look, with the mark, the page's title, minimize,
//! maximize and close. GTK draws it rather than the page, so moving, resizing, double-click to maximize and the
//! window menu stay native, the UI keeps its whole viewport, and the webview still gets no Tauri IPC.

use gtk::prelude::*;

/// Dusk's chrome in GTK CSS: the ground under the UI, hairlines for edges, Geist Mono for the title, square icon
/// buttons that light up on hover with a faint dither, and the mark's coral only on close.
const CSS: &str = "
headerbar.cram {
    min-height: 32px;
    padding: 0 4px 0 8px;
    background: rgb(6, 8, 12);
    border: none;
    border-bottom: 1px solid rgba(214, 224, 240, 0.09);
    box-shadow: none;
}
headerbar.cram .title {
    font-family: 'Geist Mono', 'JetBrains Mono', monospace;
    font-size: 11px;
    font-weight: 400;
    color: rgb(150, 158, 170);
}
headerbar.cram:backdrop .title {
    color: rgb(100, 106, 116);
}
headerbar.cram button.titlebutton {
    min-width: 26px;
    min-height: 26px;
    margin: 0 1px;
    padding: 0;
    border: 1px solid transparent;
    border-radius: 4px;
    background: none;
    box-shadow: none;
    color: rgb(150, 158, 170);
    -gtk-icon-shadow: none;
}
headerbar.cram button.titlebutton:hover {
    color: rgb(236, 240, 246);
    border-color: rgba(214, 224, 240, 0.18);
    background-image: radial-gradient(circle, rgba(214, 224, 240, 0.16) 30%, transparent 40%);
    background-size: 3px 3px;
}
headerbar.cram button.titlebutton:active {
    border-color: rgba(214, 224, 240, 0.32);
}
headerbar.cram button.titlebutton.close:hover {
    color: rgb(233, 128, 102);
    border-color: rgba(233, 128, 102, 0.45);
    background-image: radial-gradient(circle, rgba(233, 128, 102, 0.22) 30%, transparent 40%);
}
headerbar.cram:backdrop button.titlebutton {
    color: rgb(100, 106, 116);
}
headerbar.cram .titlebutton.icon {
    margin-right: 6px;
}
";

/// Puts the header bar on `window`. Call before the window is first shown: GTK can't swap the title bar of a
/// realized window.
pub fn install(window: &tauri::WebviewWindow) -> anyhow::Result<()> {
    let gtk_window = window.gtk_window()?;
    if gtk_window.is_realized() {
        anyhow::bail!("the window is already realized; keeping GTK's own title bar");
    }

    let provider = gtk::CssProvider::new();
    provider.load_from_data(CSS.as_bytes())?;
    if let Some(screen) = GtkWindowExt::screen(&gtk_window) {
        gtk::StyleContext::add_provider_for_screen(&screen, &provider, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
    }

    let header = gtk::HeaderBar::new();
    header.style_context().add_class("cram");
    header.set_show_close_button(true);
    // The window icon (the mark) on the left, the three buttons on the right, whatever the desktop's own layout.
    header.set_decoration_layout(Some("icon:minimize,maximize,close"));
    header.set_title(Some(&window.title()?));
    gtk_window.set_titlebar(Some(&header));
    header.show_all();
    Ok(())
}
