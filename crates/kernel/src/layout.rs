//! Dónde está cada cosa en la memoria física.

pub const RAM_START: usize = 0x8000_0000;
/// 128 MiB, lo que traen por defecto las dos máquinas.
pub const RAM_END: usize = RAM_START + (128 << 20);
pub const UART: usize = 0x1000_0000;
pub const FINISHER: usize = 0x0010_0000;

unsafe extern "C" {
    static __kernel_end: u8;
}

/// Primera dirección libre detrás del núcleo y su pila.
pub fn kernel_end() -> usize {
    (&raw const __kernel_end).addr()
}
