//! Lo que acuerdan el núcleo y los programas para hablarse.
//!
//! El programa pone el número de la llamada en `a7`, los argumentos desde `a0` y ejecuta `ecall`.
//! El resultado vuelve en `a0`; los últimos valores posibles son errores.

#![no_std]

use core::fmt;

/// Llamadas al sistema.
pub mod call {
    /// `exit(code)`: termina el programa.
    pub const EXIT: usize = 1;
    /// `write(address, length)`: escribe en la terminal y devuelve cuántos bytes. O todos, o
    /// ninguno.
    pub const WRITE: usize = 2;
}

const ERRORS: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CallError(usize);

impl CallError {
    pub const UNKNOWN_CALL: CallError = CallError(1);
    /// El programa ha dado una dirección que no es suya.
    pub const BAD_ADDRESS: CallError = CallError(2);
}

impl fmt::Display for CallError {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match *self {
            CallError::UNKNOWN_CALL => formatter.write_str("unknown system call"),
            CallError::BAD_ADDRESS => formatter.write_str("bad address"),
            CallError(code) => write!(formatter, "error {code}"),
        }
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
            Err(CallError::BAD_ADDRESS),
        ] {
            assert_eq!(decode(encode(result)), result);
        }
    }
}
