//! El controlador de interrupciones. Se escucha al puerto serie y a la red.

use crate::layout;

const NETWORK_SOURCE: usize = 2;
const UART_SOURCE: usize = 10;
/// Registros del modo supervisor del primer hart.
const ENABLE: usize = 0x2080;
const THRESHOLD: usize = 0x20_1000;
const CLAIM: usize = 0x20_1004;

/// Páginas que ocupan los registros que se usan.
pub const PAGES: [usize; 3] = [
    layout::PLIC,
    layout::PLIC + 0x2000,
    layout::PLIC + 0x20_1000,
];

pub fn init() {
    write(ENABLE, 1 << UART_SOURCE | 1 << NETWORK_SOURCE);
    for source in [UART_SOURCE, NETWORK_SOURCE] {
        write(source * 4, 1);
    }
    // Lo último: QEMU no revisa lo que ya estaba pendiente al habilitar una fuente.
    write(THRESHOLD, 0);
}

/// Qué dispositivo ha avisado, si hay alguno. Hay que llamar después a `complete`.
pub fn claim() -> Option<u32> {
    Some(read(CLAIM)).filter(|source| *source != 0)
}

pub fn complete(source: u32) {
    write(CLAIM, source);
}

fn register(offset: usize) -> *mut u32 {
    core::ptr::with_exposed_provenance_mut(layout::PLIC + offset)
}

fn read(offset: usize) -> u32 {
    // SAFETY: es un registro del controlador, que existe en las dos máquinas.
    unsafe { register(offset).read_volatile() }
}

fn write(offset: usize, value: u32) {
    // SAFETY: como en `read`.
    unsafe { register(offset).write_volatile(value) }
}
