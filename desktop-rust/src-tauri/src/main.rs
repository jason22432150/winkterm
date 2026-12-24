// SPDX-License-Identifier: LicenseRef-MITNC-1.0
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::Mutex;
use tauri::{
    path::BaseDirectory,
    webview::{NewWindowResponse, PermissionResponse},
    Manager, RunEvent, WebviewUrl, WebviewWindowBuilder, WindowEvent,
};
use winkterm_desktop_launcher::{navigation_allowed, Backend, Shutdown};

struct DesktopState(Mutex<Option<Backend>>);

fn main() {
    let result = tauri::Builder::default()
        .setup(|app| {
            let resource = app.path().resolve("web", BaseDirectory::Resource)?;
            let private_data = app.path().app_local_data_dir()?;
            // No PATH lookup, no user-controlled executable, no shell plugin.
            // The Tauri externalBin packager places this binary beside the
            // native executable after stripping the build-time target suffix.
            let backend = Backend::launch_adjacent(&resource, &private_data)?;
            let origin = backend.origin().to_owned();
            let page = origin.parse::<tauri::Url>()?;
            let script = backend.initialization_script()?;
            let allowed = origin.clone();
            let _window = WebviewWindowBuilder::new(app, "main", WebviewUrl::External(page))
                .title("WinkTerm Rust Desktop")
                .inner_size(1280.0, 800.0)
                .min_inner_size(720.0, 480.0)
                .incognito(true)
                .devtools(false)
                .on_navigation(move |url| navigation_allowed(&allowed, url.as_str()))
                .on_new_window(|_, _| NewWindowResponse::Deny)
                .on_permission_request(|_, _| PermissionResponse::Deny)
                .initialization_script(script)
                .build()?;
            app.manage(DesktopState(Mutex::new(Some(backend))));
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() == "main" && matches!(event, WindowEvent::Destroyed) {
                window.app_handle().exit(0);
            }
        })
        .build(tauri::generate_context!());
    match result {
        Ok(app) => app.run(|handle, event| {
            if matches!(event, RunEvent::Exit) {
                if let Some(state) = handle.try_state::<DesktopState>() {
                    if let Ok(mut guard) = state.0.lock() {
                        if let Some(mut backend) = guard.take() {
                            if backend.shutdown() != Shutdown::Graceful {
                                eprintln!("WinkTerm backend did not exit cleanly.");
                            }
                        }
                    }
                }
            }
        }),
        Err(_) => {
            eprintln!("WinkTerm desktop startup failed. Verify the bundled backend, static resources, and private app-local data directory.");
            std::process::exit(1);
        }
    }
}
