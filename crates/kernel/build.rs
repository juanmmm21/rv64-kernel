use std::env;
use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() -> Result<(), Box<dyn Error>> {
    let directory = PathBuf::from(env::var("CARGO_MANIFEST_DIR")?);
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=kernel.ld");
    println!(
        "cargo:rustc-link-arg-bins=-T{}/kernel.ld",
        directory.display()
    );

    let programs = build_programs(&directory.join("../.."))?;
    println!(
        "cargo:rustc-env=INIT_PROGRAM={}",
        programs.join("init").display()
    );
    Ok(())
}

/// Compila los programas que van dentro del núcleo y devuelve la carpeta donde quedan.
fn build_programs(root: &Path) -> Result<PathBuf, Box<dyn Error>> {
    for source in ["crates/programs", "crates/abi", "Cargo.toml", "Cargo.lock"] {
        println!("cargo:rerun-if-changed={}", root.join(source).display());
    }
    let triple = env::var("TARGET")?;
    // Carpeta propia: la del núcleo está bloqueada por el cargo que ejecuta este script.
    let output = PathBuf::from(env::var("OUT_DIR")?).join("programs");
    let status = Command::new(env::var("CARGO")?)
        .args(["build", "--package", "programs", "--profile", "program"])
        .args(["--target", &triple, "--target-dir"])
        .arg(&output)
        .current_dir(root)
        // Con `cargo clippy` se heredaría clippy como compilador.
        .env_remove("RUSTC_WORKSPACE_WRAPPER")
        .status()?;
    if !status.success() {
        return Err(format!("cannot build the programs: {status}").into());
    }
    Ok(output.join(triple).join("program"))
}
