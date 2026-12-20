fn main() {
    // The control panel is a Tauri app on macOS and Windows; other targets
    // build the CLI crates without generating Tauri context.
    println!("cargo:rerun-if-changed=ui/dist");
    // Release builds (the nightly workflow) set this to drop the "Dev" identity.
    println!("cargo:rerun-if-env-changed=UNIBOT_RELEASE");
    // Per-checkout opt-in. Only the public certificate fingerprint is used.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos")
        && std::env::var_os("UNIBOT_RELEASE").is_none()
    {
        let config = "../.tools/unibot-dev-signing";
        if std::path::Path::new(config)
            .try_exists()
            .expect("Check local signing configuration")
        {
            println!("cargo:rerun-if-changed={config}");
            let value = std::fs::read_to_string(config).expect("Read local signing configuration");
            let id = value.trim();
            assert!(
                id.len() == 40 && id.bytes().all(|b| b.is_ascii_hexdigit()),
                "Expected one code signing certificate fingerprint in {config}"
            );
            println!("cargo:rustc-env=UNIBOT_DEV_CERT={id}");
        }
    }
    if matches!(
        std::env::var("CARGO_CFG_TARGET_OS").as_deref(),
        Ok("macos" | "windows")
    ) {
        tauri_build::build();
    }
}
