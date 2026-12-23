//! Las llamadas al sistema, desde el lado del núcleo.

use core::ops::ControlFlow;

use abi::{CallError, call};

use crate::console;
use crate::paging::{BadAddress, UserSpace};
use crate::process::Process;

/// Atiende la llamada que acaba de hacer el programa. Se corta, con el código de salida, si era
/// para terminar.
pub fn handle(process: &mut Process) -> ControlFlow<usize> {
    let [first, second] = process.context.arguments();
    let result = match process.context.call_number() {
        call::EXIT => return ControlFlow::Break(first),
        call::WRITE => write(&process.space, first, second).map_err(|_| CallError::BAD_ADDRESS),
        _ => Err(CallError::UNKNOWN_CALL),
    };
    process.context.finish_call(abi::encode(result));
    ControlFlow::Continue(())
}

/// Se comprueba todo antes de escribir nada: una dirección mala no deja medio mensaje.
fn write(space: &UserSpace, start: usize, length: usize) -> Result<usize, BadAddress> {
    space
        .read(start, length)
        .try_for_each(|chunk| chunk.map(drop))?;
    for chunk in space.read(start, length) {
        console::write(chunk?);
    }
    Ok(length)
}
