fn main() {
    for name in ["POLAR_ORG", "POLAR_BENEFIT", "POLAR_API", "BUY_URL", "PORTAL_URL", "UPDATE_URL", "UPDATE_PUBKEY"] {
        println!("cargo:rerun-if-env-changed=NEXUS_{name}");
    }
    tauri_build::build()
}
