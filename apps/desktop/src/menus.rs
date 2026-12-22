//! The macOS menu bar: a few entries for what the app already does. The
//! shortcuts shown next to them come from the key bindings.

use gpui::{App, KeyBinding, Menu, MenuItem, SystemMenuType};

use crate::{
    Hide, HideOthers, ImportMusic, Minimize, OpenSearch, OpenSettings, Quit, ReceiveMusic,
    ReportProblem, ShowAll, ToggleFilters, ToggleTracklist, Zoom,
};

pub(crate) fn init(cx: &mut App) {
    cx.on_action(|_: &Hide, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());

    // No context: they work with a modal open too.
    cx.bind_keys([
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-h", Hide, None),
        KeyBinding::new("alt-cmd-h", HideOthers, None),
        KeyBinding::new("cmd-m", Minimize, None),
    ]);

    cx.set_menus([
        // macOS names the first menu after the app.
        Menu::new("Tape").items([
            MenuItem::action("Settings…", OpenSettings),
            MenuItem::separator(),
            MenuItem::os_submenu("Services", SystemMenuType::Services),
            MenuItem::separator(),
            MenuItem::action("Hide Tape", Hide),
            MenuItem::action("Hide Others", HideOthers),
            MenuItem::action("Show All", ShowAll),
            MenuItem::separator(),
            MenuItem::action("Quit Tape", Quit),
        ]),
        Menu::new("File").items([
            MenuItem::action("Import Music…", ImportMusic),
            MenuItem::action("Receive Music…", ReceiveMusic),
        ]),
        Menu::new("View").items([
            MenuItem::action("Toggle Sidebar", ToggleFilters),
            MenuItem::action("Toggle Tracklist", ToggleTracklist),
            MenuItem::separator(),
            MenuItem::action("Search", OpenSearch),
        ]),
        Menu::new("Window").items([
            MenuItem::action("Minimize", Minimize),
            MenuItem::action("Zoom", Zoom),
        ]),
        Menu::new("Help").items([MenuItem::action("Report a Problem…", ReportProblem)]),
    ]);
}
