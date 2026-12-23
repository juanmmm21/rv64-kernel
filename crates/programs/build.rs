use std::env;

fn main() {
    println!("cargo:rerun-if-changed=program.ld");
    if let Ok(directory) = env::var("CARGO_MANIFEST_DIR") {
        println!("cargo:rustc-link-arg-bins=-T{directory}/program.ld");
    }
}
