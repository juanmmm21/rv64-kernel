use std::env;

fn main() -> Result<(), env::VarError> {
    let script = env::var("DEP_VITRINE_RUNTIME_SCRIPT")?;
    println!("cargo:rustc-link-arg-bins=-T{script}");
    Ok(())
}
