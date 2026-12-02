//! Inspect ordinary and delay-loaded Windows PE imports without external tools.
//! PE layout: https://learn.microsoft.com/windows/win32/debug/pe-format
use serde::Serialize;
use std::collections::BTreeSet;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Imports {
    pub machine: u16,
    pub imports: Vec<String>,
    pub delay_imports: Vec<String>,
}

type Result<T> = std::result::Result<T, String>;

struct Reader<'a>(&'a [u8]);
impl Reader<'_> {
    fn bytes(&self, offset: usize, length: usize) -> Result<&[u8]> {
        offset
            .checked_add(length)
            .and_then(|end| self.0.get(offset..end))
            .ok_or_else(|| "Truncated or invalid PE file".into())
    }
    fn u16(&self, offset: usize) -> Result<u16> {
        Ok(u16::from_le_bytes(
            self.bytes(offset, 2)?.try_into().unwrap(),
        ))
    }
    fn u32(&self, offset: usize) -> Result<u32> {
        Ok(u32::from_le_bytes(
            self.bytes(offset, 4)?.try_into().unwrap(),
        ))
    }
}

struct Section {
    rva: usize,
    size: usize,
    raw: usize,
}
struct Image<'a> {
    reader: Reader<'a>,
    headers: usize,
    directories: usize,
    directory_count: usize,
    sections: Vec<Section>,
}
impl Image<'_> {
    fn offset(&self, rva: usize, length: usize) -> Result<usize> {
        if rva < self.headers
            && rva
                .checked_add(length)
                .is_some_and(|end| end <= self.headers)
        {
            self.reader.bytes(rva, length)?;
            return Ok(rva);
        }
        for section in &self.sections {
            if let Some(delta) = rva.checked_sub(section.rva) {
                if delta
                    .checked_add(length)
                    .is_some_and(|end| end <= section.size)
                {
                    let offset = section.raw.checked_add(delta).ok_or("Invalid PE address")?;
                    self.reader.bytes(offset, length)?;
                    return Ok(offset);
                }
            }
        }
        Err(format!(
            "PE address 0x{rva:x} is outside file-backed sections"
        ))
    }
    fn dll_name(&self, rva: usize) -> Result<String> {
        let mut bytes = Vec::new();
        for index in 0..260 {
            let address = rva.checked_add(index).ok_or("Invalid PE string address")?;
            let value = self.reader.0[self.offset(address, 1)?];
            if value == 0 {
                let name = String::from_utf8(bytes)
                    .map_err(|_| "Invalid imported DLL name")?
                    .to_ascii_lowercase();
                let base = name
                    .strip_suffix(".dll")
                    .or_else(|| name.strip_suffix(".drv"));
                if !base.is_some_and(|base| {
                    !base.is_empty()
                        && base
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
                }) {
                    return Err("Invalid imported DLL name".into());
                }
                return Ok(name);
            }
            if !value.is_ascii() {
                return Err("Invalid imported DLL name".into());
            }
            bytes.push(value);
        }
        Err("Unterminated imported DLL name".into())
    }
    fn directory(
        &self,
        index: usize,
        size: usize,
        name_offset: usize,
        delayed: bool,
    ) -> Result<Vec<String>> {
        if self.directory_count <= index {
            return Ok(Vec::new());
        }
        let entry = self.directories + index * 8;
        let rva = self.reader.u32(entry)? as usize;
        let length = self.reader.u32(entry + 4)? as usize;
        if rva == 0 && length == 0 {
            return Ok(Vec::new());
        }
        if rva == 0 || length < size {
            return Err("Invalid PE import directory".into());
        }
        let mut names = BTreeSet::new();
        for position in (0..=length - size).step_by(size) {
            let address = rva
                .checked_add(position)
                .ok_or("Invalid PE descriptor address")?;
            let descriptor = self.offset(address, size)?;
            if self
                .reader
                .bytes(descriptor, size)?
                .iter()
                .all(|byte| *byte == 0)
            {
                return Ok(names.into_iter().collect());
            }
            // Modern MSVC emits relative addresses. Fail closed on unknown layouts.
            if delayed && self.reader.u32(descriptor)? != 1 {
                return Err("Unsupported delay-import address format".into());
            }
            names.insert(self.dll_name(self.reader.u32(descriptor + name_offset)? as usize)?);
        }
        Err("Unterminated PE import directory".into())
    }
}

pub fn read_imports(bytes: &[u8]) -> Result<Imports> {
    let reader = Reader(bytes);
    if reader.u16(0)? != 0x5a4d {
        return Err("Not a Windows executable (missing MZ header)".into());
    }
    let pe = reader.u32(0x3c)? as usize;
    reader.bytes(pe, 24)?;
    if reader.u32(pe)? != 0x4550 {
        return Err("Missing PE signature".into());
    }
    let machine = reader.u16(pe + 4)?;
    let section_count = reader.u16(pe + 6)? as usize;
    let optional_size = reader.u16(pe + 20)? as usize;
    let optional = pe + 24;
    reader.bytes(optional, optional_size)?;
    let directory_start = match reader.u16(optional)? {
        0x10b => 96,
        0x20b => 112,
        _ => return Err("Unsupported PE optional header".into()),
    };
    if optional_size < directory_start {
        return Err("Truncated PE optional header".into());
    }
    let directory_count = reader.u32(optional + directory_start - 4)? as usize;
    if directory_count > (optional_size - directory_start) / 8 {
        return Err("Invalid PE data directories".into());
    }
    let headers = reader.u32(optional + 60)? as usize;
    let mut sections = Vec::new();
    for index in 0..section_count {
        let section = optional + optional_size + index * 40;
        reader.bytes(section, 40)?;
        let section = Section {
            rva: reader.u32(section + 12)? as usize,
            size: reader.u32(section + 16)? as usize,
            raw: reader.u32(section + 20)? as usize,
        };
        reader.bytes(section.raw, section.size)?;
        sections.push(section);
    }
    let image = Image {
        reader,
        headers,
        directories: optional + directory_start,
        directory_count,
        sections,
    };
    Ok(Imports {
        machine,
        imports: image.directory(1, 20, 12, false)?,
        delay_imports: image.directory(13, 32, 4, true)?,
    })
}

// Operating-system libraries only. Drivers loaded through Direct3D/OpenGL are
// provided by Windows/the GPU vendor and are not application sidecar DLLs.
const SYSTEM_DLLS: &[&str] = &[
    "advapi32.dll",
    "avrt.dll",
    "bcrypt.dll",
    "bcryptprimitives.dll",
    "cfgmgr32.dll",
    "combase.dll",
    "comctl32.dll",
    "comdlg32.dll",
    "crypt32.dll",
    "d2d1.dll",
    "d3d11.dll",
    "d3d12.dll",
    "d3dcompiler_47.dll",
    "dcomp.dll",
    "dbghelp.dll",
    "dnsapi.dll",
    "dwmapi.dll",
    "dwrite.dll",
    "dxgi.dll",
    "gdi32.dll",
    "hid.dll",
    "imm32.dll",
    "iphlpapi.dll",
    "kernel32.dll",
    "kernelbase.dll",
    "mpr.dll",
    "msimg32.dll",
    "ncrypt.dll",
    "netapi32.dll",
    "normaliz.dll",
    "ntdll.dll",
    "ole32.dll",
    "oleaut32.dll",
    "opengl32.dll",
    "powrprof.dll",
    "propsys.dll",
    "psapi.dll",
    "rpcrt4.dll",
    "runtimeobject.dll",
    "secur32.dll",
    "setupapi.dll",
    "shcore.dll",
    "shell32.dll",
    "shlwapi.dll",
    "uiautomationcore.dll",
    "urlmon.dll",
    "user32.dll",
    "userenv.dll",
    "uxtheme.dll",
    "version.dll",
    "windowscodecs.dll",
    "winhttp.dll",
    "wininet.dll",
    "winmm.dll",
    "winspool.drv",
    "wintrust.dll",
    "wldap32.dll",
    "ws2_32.dll",
    "wtsapi32.dll",
];

fn system_api_set(name: &str) -> bool {
    if name.starts_with("api-ms-win-crt-") {
        return false;
    }
    if !name.starts_with("api-ms-win-") && !name.starts_with("ext-ms-win-") {
        return false;
    }
    let Some(stem) = name.strip_suffix(".dll") else {
        return false;
    };
    let Some((prefix, version)) = stem.rsplit_once("-l") else {
        return false;
    };
    let parts: Vec<_> = version.split('-').collect();
    !prefix.is_empty()
        && prefix
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && parts.len() == 3
        && parts
            .iter()
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
}

pub fn verify_portable(imports: &Imports) -> Result<Vec<String>> {
    if ![0x8664, 0xaa64].contains(&imports.machine) {
        return Err("Expected an x64 or ARM64 Windows executable".into());
    }
    let all: Vec<_> = imports
        .imports
        .iter()
        .chain(&imports.delay_imports)
        .cloned()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    if all.is_empty() {
        return Err("No imports found; cannot validate this executable".into());
    }
    let unexpected: Vec<_> = all
        .iter()
        .filter(|name| !SYSTEM_DLLS.contains(&name.as_str()) && !system_api_set(name))
        .cloned()
        .collect();
    if !unexpected.is_empty() {
        return Err(format!(
            "Unexpected runtime DLL dependencies: {}",
            unexpected.join(", ")
        ));
    }
    Ok(all)
}
