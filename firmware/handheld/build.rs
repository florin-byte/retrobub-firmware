use std::process::Command;

fn main() {
    embuild::espidf::sysenv::output();

    // Get git commit hash
    println!("cargo:rerun-if-changed=../../.git/HEAD");
    let output = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .output()
        .expect("git command failed");
    let commit_hash = str::from_utf8(&output.stdout)
        .expect("git output invalid utf-8")
        .trim();
    println!("cargo:rustc-env=GIT_COMMIT={}", commit_hash);

    println!("cargo:rustc-link-arg=-Wl,--wrap=esp_panic_handler");

    // The functions that draw the screens, side by side in the flash (see the file).
    println!("cargo:rerun-if-changed=draw_order.ld");
    let order = std::path::Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("draw_order.ld");
    println!("cargo:rustc-link-arg=-Wl,--section-ordering-file={}", order.display());
}
