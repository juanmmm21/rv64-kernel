//! Apagar la máquina.

use crate::layout;

const SUCCESS: u32 = 0x5555;
/// El código de fallo va en los 16 bits altos.
const FAILURE: u32 = 1 << 16 | 0x3333;

pub fn off() -> ! {
    finish(SUCCESS)
}

pub fn fail() -> ! {
    finish(FAILURE)
}

fn finish(code: u32) -> ! {
    let finisher = core::ptr::with_exposed_provenance_mut::<u32>(layout::FINISHER);
    // SAFETY: el dispositivo de apagado está en esa dirección en las dos máquinas.
    unsafe { finisher.write_volatile(code) };
    // QEMU sigue ejecutando un instante después de pedírselo.
    loop {
        core::hint::spin_loop();
    }
}
