use std::env;

fn main() -> Result<(), env::VarError> {
    println!("cargo:rerun-if-changed=program.ld");
    // Le llega a los programas como DEP_VITRINE_RUNTIME_SCRIPT.
    let directory = env::var("CARGO_MANIFEST_DIR")?;
    println!("cargo:script={directory}/program.ld");
    Ok(())
}
