fn main() {
    // Full CRT static linking is selected by .cargo/config.toml. Tauri's
    // staticVCRuntime helper is disabled in tauri.conf.json because it forces
    // the UCRT back to dynamic linkage, conflicting with +crt-static/cargo-xwin.
    tauri_build::build()
}
