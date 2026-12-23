//! Lo que comparte cualquier programa de Vitrine: el arranque, las llamadas al sistema y el texto.

#![no_std]

use core::arch::asm;
use core::fmt::{self, Write};
use core::panic::PanicInfo;

use abi::{CallError, FileInfo, ProcessInfo, ProcessState, call};

/// Con el que termina un programa que ha entrado en pánico.
const PANICKED: usize = 101;

/// Declara la función principal, que recibe los argumentos y devuelve el código de salida.
#[macro_export]
macro_rules! entry {
    ($main:path) => {
        // SAFETY: el nombre lo busca el enlazador como punto de entrada y no hay otro igual.
        #[unsafe(no_mangle)]
        extern "C" fn _start(arguments: *const u8, length: usize) -> ! {
            let main: fn(&str) -> usize = $main;
            // SAFETY: el núcleo deja ahí los argumentos, que no se tocan mientras viva el programa.
            let arguments = unsafe { core::slice::from_raw_parts(arguments, length) };
            $crate::exit(main(core::str::from_utf8(arguments).unwrap_or_default()))
        }
    };
}

fn system_call(number: usize, arguments: [usize; 4]) -> Result<usize, CallError> {
    let [first, second, third, fourth] = arguments;
    let result;
    // SAFETY: el núcleo conserva todos los registros menos `a0`, y solo escribe donde se le dice.
    unsafe {
        asm!(
            "ecall",
            in("a7") number,
            inlateout("a0") first => result,
            in("a1") second,
            in("a2") third,
            in("a3") fourth,
            options(nostack),
        );
    }
    abi::decode(result)
}

pub fn exit(code: usize) -> ! {
    // Solo podría volver si el núcleo no conociera la llamada.
    loop {
        let _ = system_call(call::EXIT, [code, 0, 0, 0]);
    }
}

pub fn write(bytes: &[u8]) -> Result<usize, CallError> {
    system_call(call::WRITE, [bytes.as_ptr().addr(), bytes.len(), 0, 0])
}

/// Espera a que se teclee algo. Devuelve cuántos bytes ha dejado al principio de `buffer`.
pub fn read(buffer: &mut [u8]) -> Result<usize, CallError> {
    system_call(
        call::READ,
        [buffer.as_mut_ptr().expose_provenance(), buffer.len(), 0, 0],
    )
}

pub fn sleep(milliseconds: usize) -> Result<(), CallError> {
    system_call(call::SLEEP, [milliseconds, 0, 0, 0]).map(drop)
}

pub fn spawn(file: usize, arguments: &str, background: bool) -> Result<usize, CallError> {
    let text = arguments.as_bytes();
    let numbers = [
        file,
        text.as_ptr().addr(),
        text.len(),
        usize::from(background),
    ];
    system_call(call::SPAWN, numbers)
}

pub fn wait(process: usize) -> Result<usize, CallError> {
    system_call(call::WAIT, [process, 0, 0, 0])
}

pub fn kill(process: usize) -> Result<(), CallError> {
    system_call(call::KILL, [process, 0, 0, 0]).map(drop)
}

/// Todos los ficheros, con su número.
pub fn files() -> impl Iterator<Item = (usize, FileInfo)> {
    (0..).map_while(|file| {
        let mut bytes = [0; FileInfo::SIZE];
        let address = bytes.as_mut_ptr().expose_provenance();
        system_call(call::FILE_INFO, [file, address, 0, 0]).ok()?;
        Some((file, FileInfo::from_bytes(&bytes)))
    })
}

pub fn find_file(name: &str) -> Result<usize, CallError> {
    files()
        .find(|(_, info)| info.name.as_str() == name)
        .map(|(file, _)| file)
        .ok_or(CallError::NO_SUCH_FILE)
}

/// Lee desde `offset`. Devuelve cuántos bytes; cero es el final.
pub fn read_file(file: usize, offset: usize, buffer: &mut [u8]) -> Result<usize, CallError> {
    let address = buffer.as_mut_ptr().expose_provenance();
    system_call(call::FILE_READ, [file, offset, address, buffer.len()])
}

/// Todos los procesos que hay ahora.
pub fn processes() -> impl Iterator<Item = ProcessInfo> {
    (0..)
        .map_while(|slot| {
            let mut bytes = [0; ProcessInfo::SIZE];
            let address = bytes.as_mut_ptr().expose_provenance();
            system_call(call::PROCESS_INFO, [slot, address, 0, 0]).ok()?;
            Some(ProcessInfo::from_bytes(&bytes))
        })
        .filter(|info| info.state != ProcessState::Free)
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
macro_rules! print {
    ($($argument:tt)*) => {
        $crate::print(format_args!($($argument)*))
    };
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
