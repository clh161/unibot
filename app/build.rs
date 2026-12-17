fn main() {
    // The control panel is a Tauri app on macOS and Windows; other targets
    // build the CLI crates without generating Tauri context.
    println!("cargo:rerun-if-changed=ui/dist");
    // Release builds (the nightly workflow) set this to drop the "Dev" identity.
    println!("cargo:rerun-if-env-changed=UNIBOT_RELEASE");
    if matches!(
        std::env::var("CARGO_CFG_TARGET_OS").as_deref(),
        Ok("macos" | "windows")
    ) {
        tauri_build::build();
    }
}
