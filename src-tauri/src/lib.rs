mod convert;
mod edge;

use std::path::PathBuf;

use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::AppHandle;
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};

use convert::{Report, SourceInfo};
use edge::Mode;

const AUTOSTART_FLAG: &str = "--autostart";

/// What the ring should offer for the dragged files. With several files, only
/// formats that every one of them can become are offered.
#[tauri::command]
fn targets_for(paths: Vec<String>) -> SourceInfo {
    let mut infos = paths.iter().map(|p| convert::source_info(&PathBuf::from(p)));
    let Some(mut first) = infos.next() else {
        return convert::source_info(&PathBuf::new());
    };
    for other in infos {
        first.targets.retain(|t| other.targets.iter().any(|o| o.id == t.id));
        if other.ext != first.ext {
            first.label = "FILES".into();
            first.desc = "Mixed files".into();
        }
    }
    if first.targets.is_empty() && first.note.is_none() {
        first.note = Some("These files have no format in common".into());
    }
    first
}

#[tauri::command]
async fn convert_files(paths: Vec<String>, target: String) -> Report {
    edge::set_mode(Mode::Busy);
    tauri::async_runtime::spawn_blocking(move || {
        let mut report = Report::default();
        for p in paths {
            let path = PathBuf::from(&p);
            match convert::convert(&path, &target) {
                Ok(outs) => report
                    .outputs
                    .extend(outs.into_iter().map(|o| o.to_string_lossy().into_owned())),
                Err(e) => report
                    .errors
                    .push(format!("{}: {e}", convert::display_name(&path))),
            }
        }
        report
    })
    .await
    .unwrap_or_else(|e| Report {
        outputs: vec![],
        errors: vec![format!("Conversion crashed: {e}")],
    })
}

/// Keeps the window on screen while the UI animates (e.g. after a drop on
/// empty space) so the watcher doesn't hide it mid-animation.
#[tauri::command]
fn hold() {
    edge::set_mode(Mode::Busy);
}

#[tauri::command]
fn show_toast(app: AppHandle, center_y: Option<f64>) {
    edge::set_mode(Mode::Busy);
    edge::show_toast(&app, center_y);
}

#[tauri::command]
fn dismiss(app: AppHandle) {
    edge::hide(&app);
}

/// Called once by the page when it has loaded. Returns true if the page
/// should greet the user with a "how to use" hint.
#[tauri::command]
fn ready(app: AppHandle) -> bool {
    let autostarted = std::env::args().any(|a| a == AUTOSTART_FLAG);
    if autostarted {
        return false;
    }
    edge::set_mode(Mode::Busy);
    edge::show_toast(&app, None);
    true
}

#[tauri::command]
fn open_path(path: String, reveal: bool) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let arg = if reveal {
            format!("/select,\"{path}\"")
        } else {
            format!("\"{path}\"")
        };
        let _ = std::process::Command::new("explorer.exe").raw_arg(arg).spawn();
    }
    #[cfg(not(windows))]
    {
        let target = if reveal {
            PathBuf::from(&path).parent().map(PathBuf::from).unwrap_or_default()
        } else {
            PathBuf::from(&path)
        };
        let _ = std::process::Command::new("xdg-open").arg(target).spawn();
    }
}

fn build_tray(app: &tauri::App) -> tauri::Result<()> {
    let handle = app.handle();
    let autostart_on = handle.autolaunch().is_enabled().unwrap_or(false);

    let hint = MenuItem::with_id(app, "hint", "Drag a file to the right edge of the screen", false, None::<&str>)?;
    let autostart = CheckMenuItem::with_id(app, "autostart", "Start with Windows", true, autostart_on, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit Convile", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&hint, &PredefinedMenuItem::separator(app)?, &autostart, &quit])?;

    let autostart_item = autostart.clone();
    let mut tray = TrayIconBuilder::with_id("convile")
        .tooltip("Convile — drag a file to the right edge of the screen")
        .menu(&menu)
        .show_menu_on_left_click(true)
        .on_menu_event(move |app, event| match event.id().as_ref() {
            "quit" => app.exit(0),
            "autostart" => {
                let launcher = app.autolaunch();
                let enable = !launcher.is_enabled().unwrap_or(false);
                let _ = if enable { launcher.enable() } else { launcher.disable() };
                let _ = autostart_item.set_checked(launcher.is_enabled().unwrap_or(enable));
            }
            _ => {}
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            // Launched again while running: remind the user how it works.
            if edge::mode() == Mode::Hidden {
                use tauri::Emitter;
                edge::set_mode(Mode::Busy);
                edge::show_toast(app, None);
                let _ = app.emit("show-hint", ());
            }
        }))
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            Some(vec![AUTOSTART_FLAG]),
        ))
        .invoke_handler(tauri::generate_handler![
            targets_for,
            convert_files,
            hold,
            show_toast,
            dismiss,
            ready,
            open_path
        ])
        .setup(|app| {
            // Looking up Office in the registry takes a moment; do it now.
            std::thread::spawn(|| {
                convert::office::caps();
                convert::ffmpeg::find();
                convert::docx::fonts();
            });
            build_tray(app)?;
            edge::start_watcher(app.handle().clone());
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running Convile");
}
