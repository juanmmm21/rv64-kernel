//! Puerto serie 16550. Escribe por sondeo y avisa cuando llega algo.

use crate::layout;

const DATA: usize = 0;
const INTERRUPT_ENABLE: usize = 1;
const FIFO_CONTROL: usize = 2;
const LINE_CONTROL: usize = 3;
const LINE_STATUS: usize = 5;

const FIFO_ENABLE_AND_CLEAR: u8 = 0b111;
const EIGHT_BITS: u8 = 0b11;
const DATA_READY: u8 = 1 << 0;
const TRANSMITTER_EMPTY: u8 = 1 << 5;

pub fn init() {
    write(INTERRUPT_ENABLE, 0);
    write(LINE_CONTROL, EIGHT_BITS);
    write(FIFO_CONTROL, FIFO_ENABLE_AND_CLEAR);
}

pub fn put(byte: u8) {
    while read(LINE_STATUS) & TRANSMITTER_EMPTY == 0 {
        core::hint::spin_loop();
    }
    write(DATA, byte);
}

/// Lo siguiente que ha llegado, si hay algo.
pub fn get() -> Option<u8> {
    (read(LINE_STATUS) & DATA_READY != 0).then(|| read(DATA))
}

/// Si tiene que interrumpir cuando llegue algo.
pub fn listen(enabled: bool) {
    write(INTERRUPT_ENABLE, u8::from(enabled));
}

fn register(offset: usize) -> *mut u8 {
    core::ptr::with_exposed_provenance_mut(layout::UART + offset)
}

fn read(offset: usize) -> u8 {
    // SAFETY: los ocho registros del puerto existen en las dos máquinas y nadie más los usa.
    unsafe { register(offset).read_volatile() }
}

fn write(offset: usize, value: u8) {
    // SAFETY: como en `read`.
    unsafe { register(offset).write_volatile(value) }
}
