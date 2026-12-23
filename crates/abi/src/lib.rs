//! Lo que acuerdan el núcleo y los programas para hablarse.
//!
//! El programa pone el número de la llamada en `a7`, los argumentos desde `a0` y ejecuta `ecall`.
//! El resultado vuelve en `a0`; los últimos valores posibles son errores.

#![no_std]

use core::fmt;

mod info;

pub use info::{FileInfo, Name, ProcessInfo, ProcessState};

/// Llamadas al sistema.
pub mod call {
    /// `exit(code)`: termina el programa.
    pub const EXIT: usize = 1;
    /// `write(address, length)`: escribe en la terminal y devuelve cuántos bytes. O todos, o
    /// ninguno.
    pub const WRITE: usize = 2;
    /// `read(address, length)`: espera a que haya algo tecleado y devuelve cuántos bytes.
    pub const READ: usize = 3;
    /// `sleep(milliseconds)`.
    pub const SLEEP: usize = 4;
    /// `spawn(file, arguments, length, background)`: arranca un programa y devuelve su número. A
    /// los de segundo plano no se les puede esperar.
    pub const SPAWN: usize = 5;
    /// `wait(process)`: espera a que termine un hijo y devuelve su código de salida.
    pub const WAIT: usize = 6;
    /// `kill(process)`.
    pub const KILL: usize = 7;
    /// `file_info(file, address)`: escribe un `FileInfo`. Los ficheros se numeran desde cero.
    pub const FILE_INFO: usize = 8;
    /// `file_read(file, offset, address, length)`: devuelve cuántos bytes; cero es el final.
    pub const FILE_READ: usize = 9;
    /// `process_info(slot, address)`: escribe un `ProcessInfo`, vacío si el hueco está libre.
    pub const PROCESS_INFO: usize = 10;

    pub const NAMES: [&str; 10] = [
        "exit",
        "write",
        "read",
        "sleep",
        "spawn",
        "wait",
        "kill",
        "file_info",
        "file_read",
        "process_info",
    ];
}

/// Código de salida de un programa que no ha terminado por su cuenta.
pub const KILLED: usize = 137;
/// Procesos que caben a la vez.
pub const MAX_PROCESSES: usize = 16;
/// Lo más largo que puede ser el texto de los argumentos.
pub const MAX_ARGUMENTS: usize = 128;

const ERRORS: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CallError(usize);

impl CallError {
    pub const UNKNOWN_CALL: CallError = CallError(1);
    /// El programa ha dado una dirección que no es suya.
    pub const BAD_ADDRESS: CallError = CallError(2);
    pub const NO_SUCH_FILE: CallError = CallError(3);
    pub const NOT_EXECUTABLE: CallError = CallError(4);
    pub const OUT_OF_MEMORY: CallError = CallError(5);
    pub const TOO_MANY_PROCESSES: CallError = CallError(6);
    pub const NO_SUCH_PROCESS: CallError = CallError(7);
    pub const TOO_LONG: CallError = CallError(8);
    /// El primer programa no se puede matar: sin él no queda con quién hablar.
    pub const NOT_ALLOWED: CallError = CallError(9);
}

impl fmt::Display for CallError {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(match *self {
            CallError::UNKNOWN_CALL => "unknown system call",
            CallError::BAD_ADDRESS => "bad address",
            CallError::NO_SUCH_FILE => "no such file",
            CallError::NOT_EXECUTABLE => "not a program",
            CallError::OUT_OF_MEMORY => "out of memory",
            CallError::TOO_MANY_PROCESSES => "too many processes",
            CallError::NO_SUCH_PROCESS => "no such process",
            CallError::TOO_LONG => "too long",
            CallError::NOT_ALLOWED => "not allowed",
            CallError(code) => return write!(formatter, "error {code}"),
        })
    }
}

/// El valor que el núcleo deja en `a0`.
pub fn encode(result: Result<usize, CallError>) -> usize {
    match result {
        Ok(value) => value,
        Err(CallError(code)) => code.wrapping_neg(),
    }
}

/// Lo contrario de `encode`, para el programa.
pub fn decode(value: usize) -> Result<usize, CallError> {
    let code = value.wrapping_neg();
    if (1..ERRORS).contains(&code) {
        Err(CallError(code))
    } else {
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn results_survive_the_trip() {
        for result in [
            Ok(0),
            Ok(1 << 30),
            Err(CallError::UNKNOWN_CALL),
            Err(CallError::NOT_ALLOWED),
        ] {
            assert_eq!(decode(encode(result)), result);
        }
    }
}
