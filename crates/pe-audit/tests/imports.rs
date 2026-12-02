use pe_audit::{read_imports, verify_portable};

fn u16_at(bytes: &mut [u8], offset: usize, value: u16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}
fn u32_at(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn fixture(imports: &[&str], delayed: &[&str], machine: u16) -> Vec<u8> {
    let mut data = vec![0; 0x1200];
    u16_at(&mut data, 0, 0x5a4d);
    u32_at(&mut data, 0x3c, 0x80);
    u32_at(&mut data, 0x80, 0x4550);
    u16_at(&mut data, 0x84, machine);
    u16_at(&mut data, 0x86, 1);
    u16_at(&mut data, 0x94, 240);
    let optional = 0x98;
    u16_at(&mut data, optional, 0x20b);
    u32_at(&mut data, optional + 60, 0x200);
    u32_at(&mut data, optional + 108, 16);
    let section = optional + 240;
    u32_at(&mut data, section + 8, 0x1000);
    u32_at(&mut data, section + 12, 0x1000);
    u32_at(&mut data, section + 16, 0x1000);
    u32_at(&mut data, section + 20, 0x200);
    let mut next_name = 0x700;
    for (index, names, offset, size, name_offset, is_delay) in [
        (1, imports, 0x300, 20, 12, false),
        (13, delayed, 0x500, 32, 4, true),
    ] {
        if names.is_empty() {
            continue;
        }
        u32_at(
            &mut data,
            optional + 112 + index * 8,
            (offset + 0xe00) as u32,
        );
        u32_at(
            &mut data,
            optional + 116 + index * 8,
            ((names.len() + 1) * size) as u32,
        );
        for (i, name) in names.iter().enumerate() {
            let descriptor = offset + i * size;
            if is_delay {
                u32_at(&mut data, descriptor, 1);
            }
            u32_at(
                &mut data,
                descriptor + name_offset,
                (next_name + 0xe00) as u32,
            );
            data[next_name..next_name + name.len()].copy_from_slice(name.as_bytes());
            next_name += name.len() + 1;
        }
    }
    data
}

#[test]
fn reads_regular_and_delayed_imports_and_system_graphics() {
    let parsed = read_imports(&fixture(
        &["KERNEL32.dll", "USER32.dll", "OPENGL32.dll"],
        &["DWMAPI.dll", "d3dcompiler_47.dll"],
        0x8664,
    ))
    .unwrap();
    assert_eq!(
        parsed.imports,
        ["kernel32.dll", "opengl32.dll", "user32.dll"]
    );
    assert_eq!(parsed.delay_imports, ["d3dcompiler_47.dll", "dwmapi.dll"]);
    assert_eq!(
        verify_portable(&parsed).unwrap(),
        [
            "d3dcompiler_47.dll",
            "dwmapi.dll",
            "kernel32.dll",
            "opengl32.dll",
            "user32.dll"
        ]
    );
}

#[test]
fn arm64_and_windows_api_sets_are_allowed() {
    let parsed = read_imports(&fixture(
        &[
            "api-ms-win-core-synch-l1-2-0.dll",
            "ext-ms-win-ntuser-window-l1-1-0.dll",
        ],
        &[],
        0xaa64,
    ))
    .unwrap();
    assert_eq!(verify_portable(&parsed).unwrap().len(), 2);
}

#[test]
fn rejects_webview_codecs_and_dynamic_crt_including_delay_loads() {
    for name in [
        "WebView2Loader.dll",
        "VCRUNTIME140.dll",
        "dxcompiler.dll",
        "dxil.dll",
        "VCRUNTIME140_1.dll",
        "MSVCP140.dll",
        "ucrtbase.dll",
        "api-ms-win-crt-runtime-l1-1-0.dll",
        "libwebp.dll",
        "api-ms-win-fake-lx-1-0.dll",
    ] {
        let parsed = read_imports(&fixture(&["kernel32.dll"], &[name], 0x8664)).unwrap();
        assert!(
            verify_portable(&parsed)
                .unwrap_err()
                .contains("Unexpected runtime DLL"),
            "{name}"
        );
    }
}

#[test]
fn no_imports_and_unknown_architectures_are_not_trusted() {
    let parsed = read_imports(&fixture(&[], &[], 0x8664)).unwrap();
    assert!(verify_portable(&parsed).unwrap_err().contains("No imports"));
    let parsed = read_imports(&fixture(&["kernel32.dll"], &[], 0x14c)).unwrap();
    assert!(verify_portable(&parsed)
        .unwrap_err()
        .contains("Expected an x64 or ARM64"));
}

#[test]
fn missing_headers_and_truncated_sections_fail_closed() {
    assert!(read_imports(&[0; 64]).unwrap_err().contains("missing MZ"));
    let mut data = fixture(&["kernel32.dll"], &[], 0x8664);
    assert!(read_imports(&data[..0x720]).is_err());
    u32_at(&mut data, 0x98 + 108, 500);
    assert!(read_imports(&data)
        .unwrap_err()
        .contains("Invalid PE data directories"));
}

#[test]
fn unterminated_directories_and_unmapped_strings_fail_closed() {
    let mut data = fixture(&["kernel32.dll"], &[], 0x8664);
    u32_at(&mut data, 0x98 + 116 + 8, 20);
    assert!(read_imports(&data)
        .unwrap_err()
        .contains("Unterminated PE import"));
    let mut data = fixture(&["kernel32.dll"], &[], 0x8664);
    u32_at(&mut data, 0x30c, 0x9000);
    assert!(read_imports(&data)
        .unwrap_err()
        .contains("outside file-backed"));
}

#[test]
fn unfamiliar_delay_import_layout_is_not_silently_ignored() {
    let mut data = fixture(&["kernel32.dll"], &["WebView2Loader.dll"], 0x8664);
    u32_at(&mut data, 0x500, 0);
    assert!(read_imports(&data)
        .unwrap_err()
        .contains("Unsupported delay-import"));
}

#[test]
fn malformed_strings_and_random_truncations_return_errors_not_panics() {
    let mut data = fixture(&["../outside.dll"], &[], 0x8664);
    assert!(read_imports(&data)
        .unwrap_err()
        .contains("Invalid imported DLL name"));
    data[0x700] = 0xff;
    assert!(read_imports(&data).is_err());
    let data = fixture(&["kernel32.dll"], &[], 0x8664);
    for length in (0..data.len()).step_by(7) {
        let _ = read_imports(&data[..length]);
    }
}
