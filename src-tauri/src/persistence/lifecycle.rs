#[cfg(target_os = "macos")]
use tauri::Manager;

/// Send the native Quit command through the same flush-on-close path as the window button.
#[cfg(target_os = "macos")]
pub(crate) fn install_quit_menu(app: &tauri::App) -> tauri::Result<()> {
    use tauri::menu::{MenuItem, MenuItemKind};

    let Some(menu) = app.menu() else {
        return Ok(());
    };
    let Some(MenuItemKind::Submenu(app_menu)) = menu.items()?.into_iter().next() else {
        return Ok(());
    };
    let Some(last) = app_menu.items()?.len().checked_sub(1) else {
        return Ok(());
    };
    let quit = MenuItem::with_id(
        app,
        "lustra-save-and-quit",
        "Quit Lustra",
        true,
        Some("Cmd+Q"),
    )?;
    app_menu.remove_at(last)?;
    app_menu.append(&quit)?;
    app.on_menu_event(|app, event| {
        if event.id() == "lustra-save-and-quit" {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.close();
            }
        }
    });
    Ok(())
}

pub(crate) fn set_quit_menu_label(app: &tauri::AppHandle, label: &str) -> tauri::Result<()> {
    #[cfg(target_os = "macos")]
    {
        use tauri::menu::MenuItemKind;

        let Some(menu) = app.menu() else {
            return Ok(());
        };
        let Some(MenuItemKind::Submenu(app_menu)) = menu.items()?.into_iter().next() else {
            return Ok(());
        };
        for item in app_menu.items()? {
            if item.id().as_ref() == "lustra-save-and-quit" {
                if let MenuItemKind::MenuItem(item) = item {
                    item.set_text(label)?;
                }
                break;
            }
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (app, label);
    }
    Ok(())
}
