//! Optional, explicit per-user registration. Never changes UserChoice/defaults.
use std::{ffi::OsString, io};
use winreg::{
    RegKey, RegValue,
    enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_NONE},
};

const PROG_ID: &str = "SimpleImageViewer.Image";
const APP_KEY: &str = "Software\\SimpleImageViewer";
const APP_NAME: &str = "Simple Image Viewer";

pub fn handle_cli(args: &[OsString]) -> bool {
    if args.len() != 1 {
        return false;
    }
    let register = match args[0].to_str() {
        Some("--register-app") => true,
        Some("--unregister-app") => false,
        _ => return false,
    };
    let result = if register {
        register_app()
    } else {
        unregister_app()
    };
    if let Err(error) = result {
        eprintln!("Windows 앱 등록을 변경할 수 없습니다: {error}");
        std::process::exit(1);
    }
    // Tell Explorer to invalidate its association cache after registry updates.
    // SHCNE_ASSOCCHANGED with SHCNF_IDLIST does not use either pointer argument.
    unsafe {
        windows_sys::Win32::UI::Shell::SHChangeNotify(
            windows_sys::Win32::UI::Shell::SHCNE_ASSOCCHANGED as i32,
            windows_sys::Win32::UI::Shell::SHCNF_IDLIST,
            std::ptr::null(),
            std::ptr::null(),
        );
    }
    true
}

fn register_app() -> io::Result<()> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let exe = std::env::current_exe()?;
    let exe = exe
        .to_str()
        .ok_or_else(|| io::Error::other("Invalid executable path"))?;
    let (progid, _) = hkcu.create_subkey(format!("Software\\Classes\\{PROG_ID}"))?;
    progid.set_value("", &"Image")?;
    progid
        .create_subkey("DefaultIcon")?
        .0
        .set_value("", &format!("\"{exe}\",0"))?;
    progid
        .create_subkey("shell\\open\\command")?
        .0
        .set_value("", &format!("\"{exe}\" \"%1\""))?;
    let (capabilities, _) = hkcu.create_subkey(format!("{APP_KEY}\\Capabilities"))?;
    capabilities.set_value("ApplicationName", &APP_NAME)?;
    capabilities.set_value("ApplicationDescription", &"Portable image viewer")?;
    capabilities.set_value("ApplicationIcon", &format!("\"{exe}\",0"))?;
    let (associations, _) = capabilities.create_subkey("FileAssociations")?;
    for extension in viewer_core::supported_extensions() {
        let extension = format!(".{extension}");
        associations.set_value(&extension, &PROG_ID)?;
        hkcu.create_subkey(format!("Software\\Classes\\{extension}\\OpenWithProgids"))?
            .0
            .set_raw_value(
                PROG_ID,
                &RegValue {
                    bytes: vec![],
                    vtype: REG_NONE,
                },
            )?;
    }
    hkcu.create_subkey("Software\\RegisteredApplications")?
        .0
        .set_value(APP_NAME, &format!("{APP_KEY}\\Capabilities"))?;
    Ok(())
}

fn ignore_missing(result: io::Result<()>) -> io::Result<()> {
    match result {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

fn unregister_app() -> io::Result<()> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    // Remove only entries this application owns. Preserve other applications and UserChoice.
    for extension in viewer_core::supported_extensions() {
        match hkcu.open_subkey_with_flags(
            format!("Software\\Classes\\.{extension}\\OpenWithProgids"),
            KEY_READ | KEY_WRITE,
        ) {
            Ok(key) => ignore_missing(key.delete_value(PROG_ID))?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    match hkcu.open_subkey_with_flags("Software\\RegisteredApplications", KEY_WRITE) {
        Ok(apps) => ignore_missing(apps.delete_value(APP_NAME))?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    ignore_missing(hkcu.delete_subkey_all(format!("Software\\Classes\\{PROG_ID}")))?;
    ignore_missing(hkcu.delete_subkey_all(APP_KEY))
}
