//! Dónde está cada cosa en la memoria física.

pub const RAM_START: usize = 0x8000_0000;
/// 128 MiB, lo que traen por defecto las dos máquinas.
pub const RAM_END: usize = RAM_START + (128 << 20);
pub const PLIC: usize = 0x0c00_0000;
pub const UART: usize = 0x1000_0000;
pub const DISK: usize = 0x1000_1000;
pub const NETWORK: usize = 0x1000_2000;
pub const FINISHER: usize = 0x0010_0000;

unsafe extern "C" {
    static __text_end: u8;
    static __rodata_end: u8;
    static __stack_guard: u8;
    static __kernel_end: u8;
}

pub fn text_end() -> usize {
    (&raw const __text_end).addr()
}

pub fn rodata_end() -> usize {
    (&raw const __rodata_end).addr()
}

/// La página sin mapear que hay justo debajo de la pila.
pub fn stack_guard() -> usize {
    (&raw const __stack_guard).addr()
}

/// Primera dirección libre detrás del núcleo y su pila.
pub fn kernel_end() -> usize {
    (&raw const __kernel_end).addr()
}
