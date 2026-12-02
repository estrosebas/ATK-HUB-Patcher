fn main() {
    println!("cargo:rerun-if-changed=Cargo.toml");
    println!("cargo:rerun-if-env-changed=ATK_PATCHER_REPO");

    let repo = std::env::var("ATK_PATCHER_REPO")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "estrosebas/ATK-HUB-Patcher".to_string());
    println!("cargo:rustc-env=ATK_PATCHER_REPO={}", repo);

    let pkg_ver = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "1.0.0".to_string());
    let major = std::env::var("CARGO_PKG_VERSION_MAJOR").unwrap_or_else(|_| "1".to_string());
    let minor = std::env::var("CARGO_PKG_VERSION_MINOR").unwrap_or_else(|_| "0".to_string());
    let patch = std::env::var("CARGO_PKG_VERSION_PATCH").unwrap_or_else(|_| "0".to_string());
    let quad_ver = format!("{}.{}.{}.0", major, minor, patch);

    #[cfg(target_os = "windows")]
    {
        let mut res = winres::WindowsResource::new();
        res.set("ProductName", "ATK HUB Patcher");
        res.set("FileDescription", "Parche 100% Español y Sin Ofertas para ATK HUB");
        res.set("FileVersion", &quad_ver);
        res.set("ProductVersion", &pkg_ver);
        res.set("LegalCopyright", "ATK HUB Patcher Community");
        if std::path::Path::new("assets/app.ico").exists() {
            res.set_icon("assets/app.ico");
        }
        let manifest = format!(
            r#"<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity version="{quad_ver}" processorArchitecture="*" name="AtkHubPatcher" type="win32"/>
  <description>ATK HUB Patcher v{pkg_ver}</description>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}}"/>
    </application>
  </compatibility>
</assembly>"#,
            quad_ver = quad_ver,
            pkg_ver = pkg_ver
        );
        res.set_manifest(&manifest);
        if let Err(e) = res.compile() {
            println!("cargo:warning=winres compile failed: {}", e);
        }
    }
}
