//! Operating-system integration, separate from the egui rendering code.
mod instance;
mod launch;
#[cfg(windows)]
mod registration;

pub use instance::{Instance, InstanceStatus, start_instance};
pub use launch::image_argument;

pub fn handle_registration_cli(args: &[std::ffi::OsString]) -> bool {
    #[cfg(windows)]
    {
        registration::handle_cli(args)
    }
    #[cfg(not(windows))]
    {
        let _ = args;
        false
    }
}

/// Startup errors must be visible in a Windows GUI build without a console.
pub fn show_error(message: &str) {
    eprintln!("{message}");
    #[cfg(windows)]
    {
        let title: Vec<u16> = "Simple Image Viewer\0".encode_utf16().collect();
        let text: Vec<u16> = message
            .encode_utf16()
            .filter(|unit| *unit != 0)
            .chain(Some(0))
            .collect();
        // Both strings remain alive and null-terminated for this synchronous call.
        unsafe {
            windows_sys::Win32::UI::WindowsAndMessaging::MessageBoxW(
                std::ptr::null_mut(),
                text.as_ptr(),
                title.as_ptr(),
                windows_sys::Win32::UI::WindowsAndMessaging::MB_OK
                    | windows_sys::Win32::UI::WindowsAndMessaging::MB_ICONERROR,
            );
        }
    }
}
