//! Embeds the application icon and version information into the Windows
//! executable so Explorer, shortcuts, the taskbar and Add/Remove Programs
//! show SnipRust branding instead of a generic binary icon.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Keep in sync with `package.version` in Cargo.toml.
const VERSION: [u16; 4] = [0, 1, 0, 0];
const VERSION_TEXT: &str = "0.1.0";
const ICON: &str = "assets/sniprust.ico";

fn main() {
    println!("cargo:rerun-if-changed={ICON}");
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));

    let result = if target_env == "msvc" {
        embed_msvc()
    } else {
        embed_gnu(&manifest, &out_dir)
    };
    if let Err(e) = result {
        // Resource embedding is cosmetic: never fail the build over it.
        println!("cargo:warning=could not embed Windows icon and version info: {e}");
    }
}

/// MSVC toolchains ship `rc.exe`, which `winresource` drives correctly.
fn embed_msvc() -> Result<(), String> {
    let packed = ((VERSION[0] as u64) << 48)
        | ((VERSION[1] as u64) << 32)
        | ((VERSION[2] as u64) << 16)
        | VERSION[3] as u64;
    let mut res = winresource::WindowsResource::new();
    res.set_icon(ICON);
    res.set("ProductName", "SnipRust");
    res.set("FileDescription", "SnipRust screen capture and recorder");
    res.set("CompanyName", "SnipRust");
    res.set("LegalCopyright", "Copyright (c) 2026 SnipRust");
    res.set("OriginalFilename", "sniprust.exe");
    res.set("InternalName", "sniprust");
    res.set("FileVersion", VERSION_TEXT);
    res.set("ProductVersion", VERSION_TEXT);
    res.set_version_info(winresource::VersionInfo::FILEVERSION, packed);
    res.set_version_info(winresource::VersionInfo::PRODUCTVERSION, packed);
    res.compile().map_err(|e| e.to_string())
}

/// GNU toolchains use `windres`. It forwards include paths to its
/// preprocessor without quoting them, so any path containing spaces (such as
/// the package directory) breaks it. We therefore write the resource script
/// ourselves and invoke `windres` with paths relative to the manifest dir.
fn embed_gnu(manifest: &Path, out_dir: &Path) -> Result<(), String> {
    let rel_out = out_dir
        .strip_prefix(manifest)
        .map_err(|_| "OUT_DIR is outside the package directory, cannot relativize paths".to_string())?
        .to_string_lossy()
        .replace('\\', "/");
    let rc_abs = out_dir.join("sniprust_res.rc");
    fs::write(&rc_abs, resource_script()).map_err(|e| format!("write resource script: {e}"))?;

    let rc_rel = format!("{rel_out}/sniprust_res.rc");
    let obj_rel = format!("{rel_out}/sniprust_res.o");
    let obj_abs = out_dir.join("sniprust_res.o");
    let bfd_target = match env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default().as_str() {
        "x86_64" => "pe-x86-64",
        "x86" => "pe-i386",
        "aarch64" => "pe-aarch64-little",
        other => return Err(format!("unsupported architecture for windres: {other}")),
    };

    let windres = env::var("WINDRES").unwrap_or_else(|_| "windres".to_string());
    let mut cmd = Command::new(&windres);
    cmd.current_dir(manifest)
        .args(["--target", bfd_target]);
    if let Some(cpp) = find_preprocessor(manifest) {
        cmd.arg(format!("--preprocessor={cpp}"));
    }
    let out = cmd
        .args([&rc_rel, &obj_rel])
        .output()
        .map_err(|e| format!("failed to run {windres}: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "{windres} failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    println!("cargo:rustc-link-arg={}", obj_abs.display());
    Ok(())
}

/// Locates a C preprocessor for `windres`. GNU linkers on Windows do not
/// ship `cpp`, and rustup's self-contained `gcc` shim cannot preprocess, so we
/// probe candidates and verify they actually work. Set `SNIPRUST_CPP` to
/// point at a specific binary when none of the candidates is on `PATH`.
fn find_preprocessor(manifest: &Path) -> Option<String> {
    let mut candidates: Vec<String> = Vec::new();
    if let Ok(cpp) = env::var("SNIPRUST_CPP") {
        if !cpp.trim().is_empty() {
            candidates.push(cpp);
        }
    }
    candidates.extend(["cpp", "gcc", "clang", "x86_64-w64-mingw32-gcc", "x86_64-w64-mingw32-cpp"].map(String::from));
    candidates.into_iter().find(|candidate| {
        Command::new(candidate)
            .current_dir(manifest)
            .args(["-E", "-xc", "-"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .and_then(|mut child| {
                use std::io::Write;
                if let Some(mut stdin) = child.stdin.take() {
                    let _ = stdin.write_all(b"int sniprust_rc_probe;\n");
                }
                child.wait()
            })
            .map(|status| status.success())
            .unwrap_or(false)
    })
}

fn resource_script() -> String {
    format!(
        r#"1 ICON "{ICON}"

1 VERSIONINFO
FILEVERSION {v0},{v1},{v2},{v3}
PRODUCTVERSION {v0},{v1},{v2},{v3}
FILEFLAGSMASK 0x3fL
FILEFLAGS 0x0L
FILEOS 0x40004L
FILETYPE 0x1L
FILESUBTYPE 0x0L
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904b0"
        BEGIN
            VALUE "CompanyName", "SnipRust"
            VALUE "FileDescription", "SnipRust screen capture and recorder"
            VALUE "FileVersion", "{ver}"
            VALUE "InternalName", "sniprust"
            VALUE "LegalCopyright", "Copyright (c) 2026 SnipRust"
            VALUE "OriginalFilename", "sniprust.exe"
            VALUE "ProductName", "SnipRust"
            VALUE "ProductVersion", "{ver}"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x409, 1200
    END
END
"#,
        v0 = VERSION[0],
        v1 = VERSION[1],
        v2 = VERSION[2],
        v3 = VERSION[3],
        ver = VERSION_TEXT,
    )
}
