use std::env;

fn main() -> Result<(), env::VarError> {
    println!("cargo:rerun-if-changed=kernel.ld");
    let directory = env::var("CARGO_MANIFEST_DIR")?;
    println!("cargo:rustc-link-arg-bins=-T{directory}/kernel.ld");
    Ok(())
}
