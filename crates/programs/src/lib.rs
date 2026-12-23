//! Lo que comparte cualquier programa de Vitrine: el arranque, las llamadas al sistema y el texto.

#![no_std]

use core::arch::asm;
use core::fmt::{self, Write};
use core::panic::PanicInfo;

use abi::{CallError, call};

/// Con el que termina un programa que ha entrado en pánico.
const PANICKED: usize = 101;

/// Declara la función principal, que devuelve el código de salida.
#[macro_export]
macro_rules! entry {
    ($main:path) => {
        // SAFETY: el nombre lo busca el enlazador como punto de entrada y no hay otro igual.
        #[unsafe(no_mangle)]
        extern "C" fn _start() -> ! {
            let main: fn() -> usize = $main;
            $crate::exit(main())
        }
    };
}

fn system_call(number: usize, first: usize, second: usize) -> usize {
    let result;
    // SAFETY: el núcleo conserva todos los registros menos `a0`, y ninguna llamada escribe en la
    // memoria del programa.
    unsafe {
        asm!(
            "ecall",
            in("a7") number,
            inlateout("a0") first => result,
            in("a1") second,
            options(nostack),
        );
    }
    result
}

pub fn exit(code: usize) -> ! {
    system_call(call::EXIT, code, 0);
    unreachable!("the kernel resumed a finished program")
}

pub fn write(bytes: &[u8]) -> Result<usize, CallError> {
    abi::decode(system_call(call::WRITE, bytes.as_ptr().addr(), bytes.len()))
}

/// Junta el texto para no hacer una llamada por cada trozo.
struct Output {
    buffer: [u8; 128],
    length: usize,
}

impl Output {
    fn flush(&mut self) -> fmt::Result {
        let pending = &self.buffer[..self.length];
        self.length = 0;
        write(pending).map(drop).map_err(|_| fmt::Error)
    }
}

impl Write for Output {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        for byte in text.bytes() {
            if self.length == self.buffer.len() {
                self.flush()?;
            }
            self.buffer[self.length] = byte;
            self.length += 1;
        }
        Ok(())
    }
}

pub fn print(arguments: fmt::Arguments) {
    let mut output = Output {
        buffer: [0; 128],
        length: 0,
    };
    // Si no se puede escribir en la terminal no queda dónde contarlo: el código de salida habla.
    if output
        .write_fmt(arguments)
        .and_then(|()| output.flush())
        .is_err()
    {
        exit(PANICKED);
    }
}

#[macro_export]
macro_rules! println {
    ($($argument:tt)*) => {
        $crate::print(format_args!("{}\n", format_args!($($argument)*)))
    };
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    println!("{info}");
    exit(PANICKED)
}
