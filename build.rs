fn main() {
    // The page is in the binary.
    println!("cargo:rerun-if-changed=ui");
    tauri_build::build()
}
