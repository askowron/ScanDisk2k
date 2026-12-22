// Ikona (mapa klastrów z lupką „B”) i manifest DPI.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let n = 32usize;
    let mut px = vec![0xFF0000AAu32; n * n];
    for r in 0..5 {
        for c in 0..5 {
            let col = match r * 5 + c {
                7 => 0xFFFF5555,
                13 => 0xFFFFFF55,
                k if k < 16 => 0xFF55FFFF,
                _ => 0xFFAAAAAA,
            };
            for y in 0..4 {
                for x in 0..4 {
                    px[(2 + r * 6 + y) * n + 2 + c * 6 + x] = col;
                }
            }
        }
    }
    let mut dib: Vec<u8> = vec![];
    for v in [40u32, n as u32, 2 * n as u32, 1 | 32 << 16, 0, 0, 0, 0, 0, 0] {
        dib.extend(v.to_le_bytes());
    }
    for y in (0..n).rev() {
        px[y * n..(y + 1) * n].iter().for_each(|p| dib.extend(p.to_le_bytes()));
    }
    dib.extend(vec![0u8; n * n / 8]);
    let mut ico: Vec<u8> = vec![0, 0, 1, 0, 1, 0, n as u8, n as u8, 0, 0, 1, 0, 32, 0];
    ico.extend((dib.len() as u32).to_le_bytes());
    ico.extend(22u32.to_le_bytes());
    ico.extend(dib);
    let path = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("icon.ico");
    std::fs::write(&path, ico).unwrap();
    let mut r = winresource::WindowsResource::new();
    r.set_icon(path.to_str().unwrap());
    r.set("ProductName", "ScanDisk 2k").set("FileDescription", "ScanDisk 2k - skaner powierzchni dysku").set("LegalCopyright", "© 2026 Adam Skowroński, MIT");
    r.set_manifest(
        r#"<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
<trustInfo xmlns="urn:schemas-microsoft-com:asm.v3"><security><requestedPrivileges>
<requestedExecutionLevel level="asInvoker" uiAccess="false"/></requestedPrivileges></security></trustInfo>
<application xmlns="urn:schemas-microsoft-com:asm.v3"><windowsSettings>
<dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
<dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
</windowsSettings></application></assembly>"#,
    );
    r.compile().unwrap();
}
