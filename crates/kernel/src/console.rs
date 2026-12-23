//! Texto con formato por el puerto serie.

use core::fmt::{self, Write};

use crate::uart;

struct Console;

impl Write for Console {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        write(text.as_bytes());
        Ok(())
    }
}

pub fn write(bytes: &[u8]) {
    for &byte in bytes {
        // Una terminal necesita las dos cosas para empezar línea.
        if byte == b'\n' {
            uart::put(b'\r');
        }
        uart::put(byte);
    }
}

pub fn print(arguments: fmt::Arguments) {
    // El puerto no falla nunca: un error solo puede venir de un `Display`, y no hay a quién
    // contárselo.
    let _ = Console.write_fmt(arguments);
}

macro_rules! println {
    ($($argument:tt)*) => {
        $crate::console::print(format_args!("{}\n", format_args!($($argument)*)))
    };
}

pub(crate) use println;
