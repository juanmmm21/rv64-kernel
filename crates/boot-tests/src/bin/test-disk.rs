//! Deja en un fichero el disco de las pruebas, para arrancar el núcleo a mano o en QEMU.

use std::env;

fn main() -> Result<(), String> {
    let path = env::args().nth(1).ok_or("usage: test-disk <file>")?;
    let image = boot_tests::disk_image()?;
    std::fs::write(&path, image).map_err(|error| format!("{path}: {error}"))
}
