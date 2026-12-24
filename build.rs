//! Video kitaplığını bağlar; Windows .exe dosyasına simge, sürüm bilgisi ve DPI bildirimi ekler.
use std::{env, path::Path, process::Command};

/// libvpx hedef başına bir kez derlenir (bkz. paket/vpx/build.sh).
fn vpx() {
    let root = env::var("CARGO_MANIFEST_DIR").unwrap();
    let target = env::var("TARGET").unwrap();
    println!("cargo:rerun-if-changed=paket/vpx/build.sh");
    println!("cargo:rerun-if-changed=src/video/rv.c");
    let dir = Path::new(&root).join("target/vpx").join(&target);
    let ok = Command::new("bash").arg("paket/vpx/build.sh").arg(&target).current_dir(&root).status();
    assert!(ok.is_ok_and(|s| s.success()), "libvpx derlenemedi, bkz. paket/vpx/build.sh");
    println!("cargo:rerun-if-changed={}", dir.join("libvpx.a").display());
    println!("cargo:rustc-link-search=native={}", dir.display());
    println!("cargo:rustc-link-lib=static=vpx");
    if matches!(env::var("CARGO_CFG_TARGET_OS").as_deref(), Ok("linux" | "android")) {
        println!("cargo:rustc-link-lib=m");
    }
}

fn main() {
    vpx();
    println!("cargo:rerun-if-changed=assets");
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut r = winresource::WindowsResource::new();
    r.set_icon("assets/icon.ico")
        .set("ProductName", "Riva Desk")
        .set("FileDescription", "Riva Desk Uzak Masaüstü")
        .set_manifest(
            r#"<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
<trustInfo xmlns="urn:schemas-microsoft-com:asm.v3"><security><requestedPrivileges>
<requestedExecutionLevel level="asInvoker" uiAccess="false"/>
</requestedPrivileges></security></trustInfo>
<compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1"><application>
<supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
</application></compatibility>
<application xmlns="urn:schemas-microsoft-com:asm.v3"><windowsSettings>
<dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2, PerMonitor</dpiAwareness>
<longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>
</windowsSettings></application>
</assembly>"#,
        );
    r.compile().expect("Windows kaynakları derlenemedi");
}
