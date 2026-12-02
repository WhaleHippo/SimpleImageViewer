#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod launch;
#[cfg(windows)]
mod registration;

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
};
use tauri::{Emitter, Manager, State};
use viewer_core::Gallery;

#[derive(Default)]
struct ViewerState {
    launch_path: Mutex<Option<String>>,
    allowed: Mutex<HashSet<PathBuf>>,
    generation: AtomicU64,
    decode_lock: Mutex<()>,
}
type SharedState = Arc<ViewerState>;

#[tauri::command]
fn supported_extensions() -> &'static [&'static str] {
    viewer_core::supported_extensions()
}

#[tauri::command]
fn get_launch_path(state: State<'_, SharedState>) -> Result<Option<String>, String> {
    Ok(state
        .launch_path
        .lock()
        .map_err(|_| "앱 상태를 읽을 수 없습니다.")?
        .take())
}

#[tauri::command]
async fn open_path(path: String, state: State<'_, SharedState>) -> Result<Gallery, String> {
    let state = state.inner().clone();
    let generation = state.generation.fetch_add(1, Ordering::SeqCst) + 1;
    tauri::async_runtime::spawn_blocking(move || {
        let gallery = Gallery::open(Path::new(&path)).map_err(|e| e.to_string())?;
        let mut allowed = state
            .allowed
            .lock()
            .map_err(|_| "앱 상태를 읽을 수 없습니다.")?;
        if generation != state.generation.load(Ordering::SeqCst) {
            return Err("더 최근에 요청한 파일을 여는 중입니다.".into());
        }
        *allowed = gallery
            .files
            .iter()
            .map(|file| PathBuf::from(&file.path))
            .collect();
        Ok(gallery)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn read_image(
    path: String,
    state: State<'_, SharedState>,
) -> Result<tauri::ipc::Response, String> {
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        // Serialize decodes to bound peak memory even if requests arrive concurrently.
        let _decode = state
            .decode_lock
            .lock()
            .map_err(|_| "이미지 처리 상태를 읽을 수 없습니다.")?;
        let path = PathBuf::from(path);
        let allowed = state
            .allowed
            .lock()
            .map_err(|_| "앱 상태를 읽을 수 없습니다.")?;
        if !allowed.contains(&path) {
            return Err("현재 폴더의 이미지만 읽을 수 있습니다.".into());
        }
        // Recheck the filesystem after enumeration; never follow a replaced symlink.
        let metadata = std::fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
        if !metadata.file_type().is_file()
            || path.canonicalize().map_err(|e| e.to_string())? != path
        {
            return Err("파일 경로가 변경되었습니다. 이미지를 다시 열어 주세요.".into());
        }
        drop(allowed);
        viewer_core::decode_image(&path)
            .map(tauri::ipc::Response::new)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    #[cfg(windows)]
    if registration::handle_cli(&args) {
        return;
    }
    let state = Arc::new(ViewerState::default());
    if let Some(path) = launch::image_argument(&args, &std::env::current_dir().unwrap_or_default())
    {
        *state.launch_path.lock().unwrap() = Some(path);
    }
    let result = tauri::Builder::default()
        .manage(state)
        .plugin(tauri_plugin_single_instance::init(|app, args, cwd| {
            let args: Vec<_> = args
                .into_iter()
                .skip(1)
                .map(std::ffi::OsString::from)
                .collect();
            if let Some(path) = launch::image_argument(&args, Path::new(&cwd)) {
                let state = app.state::<SharedState>();
                // Preserve requests arriving before the frontend listener is ready.
                if let Ok(mut pending) = state.launch_path.lock() {
                    *pending = Some(path.clone());
                }
                let _ = app.emit("open-file", path);
            }
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            supported_extensions,
            get_launch_path,
            open_path,
            read_image
        ])
        .run(tauri::generate_context!());
    if let Err(error) = result {
        let message = format!(
            "Simple Image Viewer를 실행할 수 없습니다.\nMicrosoft Edge WebView2 Runtime이 설치되어 있는지 확인하세요.\n\n{error}"
        );
        eprintln!("{message}");
        #[cfg(windows)]
        {
            let title: Vec<u16> = "Simple Image Viewer\0".encode_utf16().collect();
            let message: Vec<u16> = message.encode_utf16().chain(Some(0)).collect();
            // Both strings are null-terminated and stay alive for this synchronous call.
            unsafe {
                windows_sys::Win32::UI::WindowsAndMessaging::MessageBoxW(
                    std::ptr::null_mut(),
                    message.as_ptr(),
                    title.as_ptr(),
                    windows_sys::Win32::UI::WindowsAndMessaging::MB_OK
                        | windows_sys::Win32::UI::WindowsAndMessaging::MB_ICONERROR,
                );
            }
        }
        std::process::exit(1);
    }
}
