//! Enciende el núcleo dentro de `rv64-machine`, donde se puede mirar por dentro mientras corre.

use std::path::PathBuf;
use std::process::Command;
use std::sync::LazyLock;

use rv64_core::{ElfImage, Event, Machine};

const TARGET: &str = "riscv64imac-unknown-none-elf";
const RAM: usize = 128 << 20;

/// Se compila aquí para no probar nunca un núcleo viejo.
static KERNEL: LazyLock<Result<Vec<u8>, String>> = LazyLock::new(|| {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let output = Command::new(env!("CARGO"))
        .args([
            "build",
            "--release",
            "--package",
            "kernel",
            "--target",
            TARGET,
            "--target-dir",
        ])
        .arg(root.join("target"))
        .current_dir(&root)
        .output()
        .map_err(|error| format!("cargo: {error}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned());
    }
    let path = root.join("target").join(TARGET).join("release/kernel");
    std::fs::read(&path).map_err(|error| format!("{}: {error}", path.display()))
});

/// Una máquina recién encendida con el núcleo cargado.
pub fn machine() -> Result<Machine, String> {
    let kernel = KERNEL.as_ref().map_err(Clone::clone)?;
    let image = ElfImage::parse(kernel).map_err(|error| error.to_string())?;
    let mut machine = Machine::new(RAM);
    machine.load(&image).map_err(|error| error.to_string())?;
    Ok(machine)
}

/// Avanza paso a paso hasta que se cumpla la condición. Devuelve si llegó a cumplirse.
pub fn run_until(
    machine: &mut Machine,
    max_steps: u64,
    mut condition: impl FnMut(&Machine, Event) -> bool,
) -> bool {
    (0..max_steps).any(|_| {
        let event = machine.step();
        condition(machine, event)
    })
}
