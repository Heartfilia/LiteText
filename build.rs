fn main() {
    println!("cargo:rerun-if-changed=assets/app-icon.ico");
    println!("cargo:rerun-if-env-changed=LITETEXT_VERSION");
    println!("cargo:rerun-if-env-changed=LITETEXT_COMMIT");
    println!("cargo:rerun-if-env-changed=GITHUB_SHA");
    let version = std::env::var("LITETEXT_VERSION").unwrap_or_else(|_| "dev".into());
    assert!(!version.contains(['\n', '\r']), "Invalid release version");
    let parsed = if version == "dev" {
        semver::Version::parse(env!("CARGO_PKG_VERSION")).expect("Invalid Cargo version")
    } else {
        semver::Version::parse(version.strip_prefix('v').unwrap_or(&version))
            .expect("LITETEXT_VERSION must be a semver tag, for example v1.2.3")
    };
    let commit = std::env::var("LITETEXT_COMMIT")
        .or_else(|_| std::env::var("GITHUB_SHA"))
        .unwrap_or_else(|_| "local".into());
    assert!(
        commit == "local" || commit.bytes().all(|b| b.is_ascii_hexdigit()),
        "Invalid build commit"
    );
    println!("cargo:rustc-env=LITETEXT_VERSION={version}");
    println!("cargo:rustc-env=LITETEXT_COMMIT={commit}");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        assert!(
            [parsed.major, parsed.minor, parsed.patch]
                .into_iter()
                .all(|n| n <= u16::MAX as u64),
            "Windows version components must fit in 16 bits"
        );
        let packed = (parsed.major << 48) | (parsed.minor << 32) | (parsed.patch << 16);
        let display = if version == "dev" {
            format!("{parsed}-dev")
        } else {
            parsed.to_string()
        };
        winresource::WindowsResource::new()
            .set_icon("assets/app-icon.ico")
            .set("ProductName", "LiteText")
            .set("FileDescription", "LiteText text editor")
            .set("FileVersion", &display)
            .set("ProductVersion", &display)
            .set_version_info(winresource::VersionInfo::FILEVERSION, packed)
            .set_version_info(winresource::VersionInfo::PRODUCTVERSION, packed)
            .compile()
            .expect("Unable to embed Windows executable icon/version");
    }
}
