use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    // Force build.rs to run on every build so APP_BUILD_VERSION reflects current build date/time.
    println!("cargo:rerun-if-changed=__always_refresh_build_version__");

    let now = chrono::Local::now();
    let yy = now.format("%y").to_string();
    let mmdd = now.format("%m%d").to_string();
    let hhmm = now.format("%H%M").to_string();
    let version_str = format!("{}.{}.{}", yy, mmdd, hhmm);

    println!("cargo:rustc-env=APP_BUILD_VERSION={}", version_str);

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let rc_exe = find_rc_exe().expect(
        "Không tìm thấy rc.exe (Windows SDK) để nhúng icon, manifest và VersionInfo vào file .exe",
    );

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR missing"));
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));

    let v1: u16 = yy.parse().unwrap_or(0);
    let v2: u16 = mmdd.parse().unwrap_or(0);
    let v3: u16 = hhmm.parse().unwrap_or(0);
    let numeric_version = format!("{},{},{},0", v1, v2, v3);

    let manifest_path = out_dir.join("app.manifest");
    write_manifest(&manifest_path, &numeric_version);

    let server_ico = manifest_dir.join("assets").join("server.ico");
    let client_ico = manifest_dir.join("assets").join("client.ico");

    let server_res = compile_rc(
        &rc_exe,
        &out_dir,
        "server",
        &server_ico,
        &manifest_path,
        &numeric_version,
        &version_str,
        "Simple File Explorer Server",
        "simple-file-explorer",
        "simple-file-explorer.exe",
        "Web File Explorer & Integrated Upload Server",
    );

    let client_res = compile_rc(
        &rc_exe,
        &out_dir,
        "client",
        &client_ico,
        &manifest_path,
        &numeric_version,
        &version_str,
        "Simple File Explorer Upload Client",
        "upload-client",
        "upload-client.exe",
        "Native Windows Drag-and-Drop Upload Client",
    );

    println!(
        "cargo:rustc-link-arg-bin=simple-file-explorer={}",
        server_res.display()
    );
    println!(
        "cargo:rustc-link-arg-bin=upload-client={}",
        client_res.display()
    );
}

fn write_manifest(path: &Path, numeric_version: &str) {
    let ver_dot = numeric_version.replace(',', ".");
    let manifest = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity
    version="{ver_dot}"
    processorArchitecture="*"
    name="caophuocdanh.SimpleFileExplorer"
    type="win32"
  />
  <description>Simple File Explorer</description>
  <dependency>
    <dependentAssembly>
      <assemblyIdentity
        type="win32"
        name="Microsoft.Windows.Common-Controls"
        version="6.0.0.0"
        processorArchitecture="*"
        publicKeyToken="6595b64144ccf1df"
        language="*"
      />
    </dependentAssembly>
  </dependency>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2, system</dpiAwareness>
      <activeCodePage xmlns="http://schemas.microsoft.com/SMI/2019/WindowsSettings">UTF-8</activeCodePage>
    </windowsSettings>
  </application>
</assembly>
"#
    );
    fs::write(path, manifest).expect("Không thể ghi app.manifest");
}

#[allow(clippy::too_many_arguments)]
fn compile_rc(
    rc_exe: &Path,
    out_dir: &Path,
    name: &str,
    ico_path: &Path,
    manifest_path: &Path,
    numeric_version: &str,
    version_str: &str,
    file_description: &str,
    internal_name: &str,
    original_filename: &str,
    comments: &str,
) -> PathBuf {
    let ico_escaped = ico_path.to_string_lossy().replace('\\', "\\\\");
    let manifest_escaped = manifest_path.to_string_lossy().replace('\\', "\\\\");
    let rc_content = format!(
        r#"#pragma code_page(65001)
1 ICON "{ico_escaped}"
1 24 "{manifest_escaped}"

1 VERSIONINFO
FILEVERSION {numeric_version}
PRODUCTVERSION {numeric_version}
FILEFLAGSMASK 0x3fL
FILEFLAGS 0x0L
FILEOS 0x40004L
FILETYPE 0x1L
FILESUBTYPE 0x0L
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904B0"
        BEGIN
            VALUE "CompanyName", "caophuocdanh\0"
            VALUE "FileDescription", "{file_description}\0"
            VALUE "FileVersion", "{version_str}\0"
            VALUE "InternalName", "{internal_name}\0"
            VALUE "LegalCopyright", "Copyright (c) 2026 Cao Phuoc Danh\0"
            VALUE "OriginalFilename", "{original_filename}\0"
            VALUE "ProductName", "Simple File Explorer\0"
            VALUE "ProductVersion", "{version_str}\0"
            VALUE "Comments", "{comments}\0"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x0409, 1200
    END
END
"#
    );

    let rc_file = out_dir.join(format!("{}.rc", name));
    let res_file = out_dir.join(format!("{}.res", name));
    fs::write(&rc_file, rc_content).expect("Không thể ghi file .rc");

    let status = Command::new(rc_exe)
        .arg("/nologo")
        .arg("/fo")
        .arg(&res_file)
        .arg(&rc_file)
        .status()
        .expect("Không thể chạy rc.exe");

    if !status.success() {
        panic!("rc.exe biên dịch {} thất bại", rc_file.display());
    }

    res_file
}

fn find_rc_exe() -> Option<PathBuf> {
    if let Ok(output) = Command::new("where").arg("rc.exe").output() {
        if output.status.success() {
            if let Some(line) = String::from_utf8_lossy(&output.stdout).lines().next() {
                let p = PathBuf::from(line.trim());
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }

    let kits_bin = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    if kits_bin.is_dir() {
        let mut versions: Vec<PathBuf> = fs::read_dir(kits_bin)
            .ok()?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        versions.sort();
        versions.reverse();
        for ver_dir in versions {
            let candidate = ver_dir.join("x64").join("rc.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    None
}
