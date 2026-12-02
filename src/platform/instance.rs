use std::{
    path::PathBuf,
    sync::{Arc, Mutex, mpsc},
};

// The message thread only invokes this callback to wake the GUI; rendering stays
// on egui's own thread. The callback must not block or panic.
type Wakeup = Arc<Mutex<Option<Arc<dyn Fn() + Send + Sync>>>>;

pub struct Instance {
    pub receiver: mpsc::Receiver<Option<PathBuf>>,
    wakeup: Wakeup,
    #[cfg(windows)]
    _native: windows::NativeInstance,
    #[cfg(not(windows))]
    _sender: mpsc::Sender<Option<PathBuf>>,
}

impl Instance {
    /// Install `move || ctx.request_repaint()` after the GUI context is ready.
    pub fn set_wakeup(&mut self, callback: impl Fn() + Send + Sync + 'static) {
        if let Ok(mut wakeup) = self.wakeup.lock() {
            *wakeup = Some(Arc::new(callback));
        }
    }
}

pub enum InstanceStatus {
    Primary(Instance),
    #[cfg_attr(not(windows), allow(dead_code))]
    Forwarded,
}

/// On Windows, send the image to the existing process or retain the instance
/// guard for the new GUI's entire lifetime. The initial image is not queued for
/// the primary process: the caller already owns it and can open it directly.
pub fn start_instance(initial_path: Option<PathBuf>) -> Result<InstanceStatus, String> {
    #[cfg(windows)]
    {
        windows::start(initial_path)
    }
    #[cfg(not(windows))]
    {
        let _ = initial_path;
        let (sender, receiver) = mpsc::channel();
        Ok(InstanceStatus::Primary(Instance {
            receiver,
            wakeup: Arc::new(Mutex::new(None)),
            _sender: sender,
        }))
    }
}

// Transport is tested without a desktop. Windows paths are carried as UTF-16 so
// Korean, spaces, '#' and even non-Unicode OS paths are never split or escaped.
#[cfg(any(windows, test))]
mod protocol {
    use std::{
        ffi::OsString,
        path::{Path, PathBuf},
    };

    pub const MAX_MESSAGE_BYTES: usize = 64 * 1024;
    #[cfg(windows)]
    pub const COPYDATA_TAG: usize = 0x5349_5631; // SIV1

    pub fn encode(path: Option<&Path>) -> Result<Vec<u16>, String> {
        let Some(path) = path else {
            return Ok(vec![0]);
        };
        if !path.is_absolute() {
            return Err("이미지 경로는 실행한 폴더에서 먼저 해석해야 합니다.".into());
        }
        #[cfg(windows)]
        let units: Vec<u16> = {
            use std::os::windows::ffi::OsStrExt;
            path.as_os_str().encode_wide().collect()
        };
        #[cfg(not(windows))]
        let units: Vec<u16> = path
            .to_str()
            .ok_or("경로를 표시할 수 없습니다.")?
            .encode_utf16()
            .collect();
        if units.is_empty() || units.contains(&0) || (units.len() + 1) * 2 > MAX_MESSAGE_BYTES {
            return Err("이미지 경로가 너무 길거나 올바르지 않습니다.".into());
        }
        let mut encoded = Vec::with_capacity(units.len() + 1);
        encoded.push(1);
        encoded.extend(units);
        Ok(encoded)
    }

    pub fn decode(units: &[u16]) -> Option<Option<PathBuf>> {
        if units.len() * 2 > MAX_MESSAGE_BYTES {
            return None;
        }
        if units == [0] {
            return Some(None);
        }
        if units.first() != Some(&1) || units.len() < 2 || units[1..].contains(&0) {
            return None;
        }
        #[cfg(windows)]
        let text = {
            use std::os::windows::ffi::OsStringExt;
            OsString::from_wide(&units[1..])
        };
        #[cfg(not(windows))]
        let text = OsString::from(String::from_utf16(&units[1..]).ok()?);
        let path = PathBuf::from(text);
        path.is_absolute().then_some(Some(path))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn forwarding_preserves_absolute_unicode_paths_and_focus_requests() {
            let path = std::env::temp_dir().join("한글 사진 #1 & space.png");
            assert_eq!(decode(&encode(Some(&path)).unwrap()), Some(Some(path)));
            assert_eq!(decode(&encode(None).unwrap()), Some(None));
        }

        #[test]
        fn rejects_malformed_and_relative_messages() {
            for data in [
                vec![],
                vec![2],
                vec![0, 1],
                vec![1],
                vec![1, 0],
                vec![1, b'x' as u16],
            ] {
                assert!(decode(&data).is_none());
            }
            assert!(encode(Some(Path::new("relative.png"))).is_err());
            assert!(decode(&vec![1; MAX_MESSAGE_BYTES / 2 + 1]).is_none());
            let oversized = std::env::temp_dir().join("x".repeat(MAX_MESSAGE_BYTES));
            assert!(encode(Some(&oversized)).is_err());
        }
    }
}

#[cfg(windows)]
mod windows {
    use super::{Instance, InstanceStatus, Wakeup, protocol};
    use std::{
        io,
        path::PathBuf,
        ptr,
        sync::{Arc, Mutex, mpsc},
        thread::{self, JoinHandle},
        time::{Duration, Instant},
    };
    use windows_sys::Win32::{
        Foundation::{
            CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, LRESULT, WPARAM,
        },
        System::{
            DataExchange::COPYDATASTRUCT,
            LibraryLoader::GetModuleHandleW,
            Threading::{CreateMutexW, GetCurrentThreadId},
        },
        UI::WindowsAndMessaging::{
            AllowSetForegroundWindow, CREATESTRUCTW, CreateWindowExW, DefWindowProcW,
            DestroyWindow, DispatchMessageW, FindWindowExW, GWLP_USERDATA, GetMessageW,
            GetWindowLongPtrW, GetWindowThreadProcessId, HWND_MESSAGE, MSG, PostQuitMessage,
            PostThreadMessageW, RegisterClassW, SMTO_ABORTIFHUNG, SMTO_BLOCK, SendMessageTimeoutW,
            SetWindowLongPtrW, TranslateMessage, UnregisterClassW, WM_COPYDATA, WM_DESTROY,
            WM_NCCREATE, WM_NCDESTROY, WM_QUIT, WNDCLASSW,
        },
    };

    const MUTEX_NAME: &str = r"Local\com.whalehippo.simpleimageviewer-sim";
    const WINDOW_CLASS: &str = "SimpleImageViewer.Egui.Instance.v1";

    struct Handle(HANDLE);
    impl Drop for Handle {
        fn drop(&mut self) {
            // The mutex is never acquired; its open handle alone owns the name.
            // Closing it must not call ReleaseMutex from a different thread.
            unsafe {
                CloseHandle(self.0);
            }
        }
    }

    pub struct NativeInstance {
        thread_id: u32,
        thread: Option<JoinHandle<()>>,
        _mutex: Handle,
    }

    impl Drop for NativeInstance {
        fn drop(&mut self) {
            // GetMessage's queue exists before readiness is signaled. WM_QUIT
            // lets the owning thread destroy its own message-only window.
            unsafe {
                PostThreadMessageW(self.thread_id, WM_QUIT, 0, 0);
            }
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }

    struct WindowState {
        sender: mpsc::Sender<Option<PathBuf>>,
        wakeup: Wakeup,
    }

    fn wide(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(Some(0)).collect()
    }

    fn system_error(context: &str) -> String {
        format!("{context}: {}", io::Error::last_os_error())
    }

    pub fn start(initial_path: Option<PathBuf>) -> Result<InstanceStatus, String> {
        start_named(initial_path, MUTEX_NAME, WINDOW_CLASS)
    }

    fn start_named(
        initial_path: Option<PathBuf>,
        mutex_name: &str,
        window_class: &str,
    ) -> Result<InstanceStatus, String> {
        let name = wide(mutex_name);
        // FALSE avoids thread ownership entirely; the first creator is identified
        // using the last-error result immediately after CreateMutexW.
        let raw_mutex = unsafe { CreateMutexW(ptr::null(), 0, name.as_ptr()) };
        if raw_mutex.is_null() {
            return Err(system_error("앱 실행 상태를 확인할 수 없습니다"));
        }
        let already_running = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        let mutex = Handle(raw_mutex);
        if already_running {
            forward(initial_path.as_deref(), window_class)?;
            return Ok(InstanceStatus::Forwarded);
        }

        let (sender, receiver) = mpsc::channel();
        let wakeup: Wakeup = Arc::new(Mutex::new(None));
        let state = WindowState {
            sender,
            wakeup: wakeup.clone(),
        };
        let window_class = window_class.to_owned();
        let (ready_sender, ready_receiver) = mpsc::sync_channel(1);
        let thread = thread::Builder::new()
            .name("file-open-listener".into())
            .spawn(move || run_message_window(state, ready_sender, &window_class))
            .map_err(|error| format!("파일 열기 수신기를 시작할 수 없습니다: {error}"))?;
        let result = ready_receiver.recv();
        match result {
            Ok(Ok(thread_id)) => Ok(InstanceStatus::Primary(Instance {
                receiver,
                wakeup,
                _native: NativeInstance {
                    thread_id,
                    thread: Some(thread),
                    _mutex: mutex,
                },
            })),
            Ok(Err(error)) => {
                let _ = thread.join();
                Err(error)
            }
            Err(error) => {
                let _ = thread.join();
                Err(format!("파일 열기 수신기가 종료되었습니다: {error}"))
            }
        }
    }

    fn forward(path: Option<&std::path::Path>, window_class: &str) -> Result<(), String> {
        let data = protocol::encode(path)?;
        let class = wide(window_class);
        let deadline = Instant::now() + Duration::from_secs(5);
        let window = loop {
            let window = unsafe {
                FindWindowExW(
                    HWND_MESSAGE,
                    ptr::null_mut(),
                    class.as_ptr(),
                    class.as_ptr(),
                )
            };
            if !window.is_null() {
                break window;
            }
            if Instant::now() >= deadline {
                return Err(
                    "이미 실행 중인 앱에 연결할 수 없습니다. 기존 창을 닫고 다시 열어 주세요."
                        .into(),
                );
            }
            thread::sleep(Duration::from_millis(25));
        };
        let mut owner_pid = 0;
        unsafe {
            GetWindowThreadProcessId(window, &mut owner_pid);
            if owner_pid != 0 {
                AllowSetForegroundWindow(owner_pid);
            }
        }
        let packet = COPYDATASTRUCT {
            dwData: protocol::COPYDATA_TAG,
            cbData: (data.len() * 2) as u32,
            lpData: data.as_ptr() as *mut _,
        };
        let mut accepted = 0;
        // WM_COPYDATA is synchronous: data and packet remain alive until Windows
        // finishes copying them. The receiver immediately copies into owned data.
        let sent = unsafe {
            SendMessageTimeoutW(
                window,
                WM_COPYDATA,
                0,
                &packet as *const _ as isize,
                SMTO_ABORTIFHUNG | SMTO_BLOCK,
                5_000,
                &mut accepted,
            )
        };
        if sent == 0 || accepted != 1 {
            return Err(
                "실행 중인 앱이 파일 열기 요청에 응답하지 않았습니다. 잠시 후 다시 시도해 주세요."
                    .into(),
            );
        }
        Ok(())
    }

    fn run_message_window(
        mut state: WindowState,
        ready: mpsc::SyncSender<Result<u32, String>>,
        window_class: &str,
    ) {
        let class = wide(window_class);
        let module = unsafe { GetModuleHandleW(ptr::null()) };
        let window_class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: module,
            lpszClassName: class.as_ptr(),
            ..Default::default()
        };
        if unsafe { RegisterClassW(&window_class) } == 0 {
            let _ = ready.send(Err(system_error("파일 열기 수신 창을 등록할 수 없습니다")));
            return;
        }
        // state stays at this stack address until DestroyWindow completes on this
        // same thread, so GWLP_USERDATA never outlives the sender/callback.
        let window = unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                class.as_ptr(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                ptr::null_mut(),
                module,
                &mut state as *mut _ as *const _,
            )
        };
        if window.is_null() {
            let error = system_error("파일 열기 수신 창을 만들 수 없습니다");
            unsafe {
                UnregisterClassW(class.as_ptr(), module);
            }
            let _ = ready.send(Err(error));
            return;
        }
        let thread_id = unsafe { GetCurrentThreadId() };
        if ready.send(Ok(thread_id)).is_ok() {
            let mut message = MSG::default();
            loop {
                let result = unsafe { GetMessageW(&mut message, ptr::null_mut(), 0, 0) };
                if result <= 0 {
                    break;
                }
                unsafe {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
        }
        unsafe {
            DestroyWindow(window);
            UnregisterClassW(class.as_ptr(), module);
        }
    }

    unsafe extern "system" fn window_proc(
        window: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match message {
            WM_NCCREATE => {
                // Windows supplies a valid CREATESTRUCTW for this message.
                let create = unsafe { &*(lparam as *const CREATESTRUCTW) };
                unsafe {
                    SetWindowLongPtrW(window, GWLP_USERDATA, create.lpCreateParams as isize);
                }
                1
            }
            WM_COPYDATA => {
                let state =
                    unsafe { GetWindowLongPtrW(window, GWLP_USERDATA) } as *const WindowState;
                if state.is_null() || lparam == 0 {
                    return 0;
                }
                // Windows marshals COPYDATASTRUCT and its payload for WM_COPYDATA.
                let packet = unsafe { &*(lparam as *const COPYDATASTRUCT) };
                let size = packet.cbData as usize;
                if packet.dwData != protocol::COPYDATA_TAG
                    || packet.lpData.is_null()
                    || !(2..=protocol::MAX_MESSAGE_BYTES).contains(&size)
                    || !size.is_multiple_of(2)
                {
                    return 0;
                }
                let bytes = unsafe { std::slice::from_raw_parts(packet.lpData.cast::<u8>(), size) };
                let units: Vec<u16> = bytes
                    .chunks_exact(2)
                    .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                    .collect();
                let Some(path) = protocol::decode(&units) else {
                    return 0;
                };
                let state = unsafe { &*state };
                if state.sender.send(path).is_err() {
                    return 0;
                }
                let wakeup = state
                    .wakeup
                    .lock()
                    .ok()
                    .and_then(|callback| callback.clone());
                if let Some(wakeup) = wakeup {
                    wakeup();
                }
                1
            }
            WM_NCDESTROY => {
                unsafe {
                    SetWindowLongPtrW(window, GWLP_USERDATA, 0);
                }
                unsafe { DefWindowProcW(window, message, wparam, lparam) }
            }
            WM_DESTROY => {
                unsafe {
                    PostQuitMessage(0);
                }
                0
            }
            _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn native_message_window_forwards_files_focus_and_releases_its_name() {
            // Never send a test image to a real user's running viewer.
            let suffix = format!(
                "{}.{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            );
            let mutex = format!(r"Local\SimpleImageViewer.Test.{suffix}");
            let class = format!("SimpleImageViewer.Test.{suffix}");
            let InstanceStatus::Primary(mut instance) = start_named(None, &mutex, &class).unwrap()
            else {
                panic!("A unique test mutex must create the primary receiver");
            };
            let (awakened, wakeups) = mpsc::channel();
            instance.set_wakeup(move || {
                let _ = awakened.send(());
            });
            let image = std::env::temp_dir().join("한글 사진 #1.png");
            assert!(matches!(
                start_named(Some(image.clone()), &mutex, &class).unwrap(),
                InstanceStatus::Forwarded
            ));
            assert_eq!(
                instance
                    .receiver
                    .recv_timeout(Duration::from_secs(2))
                    .unwrap(),
                Some(image)
            );
            wakeups.recv_timeout(Duration::from_secs(2)).unwrap();
            assert!(matches!(
                start_named(None, &mutex, &class).unwrap(),
                InstanceStatus::Forwarded
            ));
            assert_eq!(
                instance
                    .receiver
                    .recv_timeout(Duration::from_secs(2))
                    .unwrap(),
                None
            );
            wakeups.recv_timeout(Duration::from_secs(2)).unwrap();
            drop(instance);
            assert!(matches!(
                start_named(None, &mutex, &class).unwrap(),
                InstanceStatus::Primary(_)
            ));
        }
    }
}
