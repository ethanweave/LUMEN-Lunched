fn main() {
    println!("cargo:rerun-if-env-changed=LUMEN_MICROSOFT_CLIENT_ID");
    tauri_build::build()
}
