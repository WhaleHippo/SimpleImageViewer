use std::{env, fs, path::PathBuf};

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut arguments = env::args_os().skip(1);
    let executable = PathBuf::from(
        arguments
            .next()
            .ok_or("Usage: pe-audit EXE [REPORT.json]")?,
    );
    let report = arguments.next().map(PathBuf::from);
    if arguments.next().is_some() {
        return Err("Usage: pe-audit EXE [REPORT.json]".into());
    }
    let parsed = pe_audit::read_imports(&fs::read(&executable)?)?;
    let imports = pe_audit::verify_portable(&parsed)?;
    if let Some(path) = report {
        let report = serde_json::json!({
            "executable": fs::canonicalize(&executable)?.to_string_lossy(),
            "architecture": if parsed.machine == 0x8664 { "x64" } else { "arm64" },
            "imports": parsed.imports,
            "delayImports": parsed.delay_imports,
            "note": "Direct and delay-loaded PE imports are checked. Dynamically loaded Windows/GPU driver components are outside this audit."
        });
        fs::write(path, serde_json::to_string_pretty(&report)? + "\n")?;
    }
    println!(
        "Verified {} Windows system DLL imports; no external DLL imports.",
        imports.len()
    );
    for name in imports {
        println!("{name}");
    }
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}
