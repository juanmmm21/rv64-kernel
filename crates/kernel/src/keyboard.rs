//! Lo tecleado que aún no ha leído ningún programa.

use crate::{plic, uart};

const CAPACITY: usize = 256;
const CONTROL_C: u8 = 3;

pub struct Keyboard {
    bytes: [u8; CAPACITY],
    start: usize,
    length: usize,
}

impl Keyboard {
    pub fn new() -> Keyboard {
        uart::listen(true);
        plic::init();
        Keyboard {
            bytes: [0; CAPACITY],
            start: 0,
            length: 0,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.length == 0
    }

    /// Recoge lo que haya llegado. Ctrl+C se ofrece antes a `interrupt`, y si dice que no le sirve
    /// se guarda como cualquier otra tecla.
    pub fn poll(&mut self, mut interrupt: impl FnMut() -> bool) {
        let source = plic::claim();
        while self.length < CAPACITY {
            let Some(byte) = uart::get() else { break };
            if byte != CONTROL_C || !interrupt() {
                self.bytes[(self.start + self.length) % CAPACITY] = byte;
                self.length += 1;
            }
        }
        // Sin sitio, lo que falta espera en el puerto, que tiene que dejar de avisar o no
        // correría nada más.
        uart::listen(self.length < CAPACITY);
        if let Some(source) = source {
            plic::complete(source);
        }
    }

    /// Copia lo primero que se tecleó, sin quitarlo.
    pub fn peek(&self, buffer: &mut [u8]) -> usize {
        let length = self.length.min(buffer.len());
        for (index, byte) in buffer[..length].iter_mut().enumerate() {
            *byte = self.bytes[(self.start + index) % CAPACITY];
        }
        length
    }

    pub fn discard(&mut self, length: usize) {
        self.start = (self.start + length) % CAPACITY;
        self.length -= length;
    }
}
