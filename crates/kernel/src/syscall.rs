//! Las llamadas al sistema, desde el lado del núcleo.

use abi::{CallError, FileInfo, MAX_ARGUMENTS, Name, ProcessState, call};

use crate::paging::{BadAddress, UserSpace};
use crate::process::Wait;
use crate::scheduler::Scheduler;
use crate::{clock, console, files};

/// Cómo sigue un programa después de su llamada.
pub enum Outcome {
    Return(Result<usize, CallError>),
    Sleep(usize),
    /// Todavía no se puede contestar: se repite cuando se cumpla.
    Retry(Wait),
    Exit(usize),
}

impl From<BadAddress> for CallError {
    fn from(_: BadAddress) -> CallError {
        CallError::BAD_ADDRESS
    }
}

/// Atiende la llamada que tiene a medias el programa de ese hueco.
pub fn handle(scheduler: &mut Scheduler, index: usize) -> Outcome {
    let Some(process) = scheduler.process_mut(index) else {
        return Outcome::Return(Err(CallError::NO_SUCH_PROCESS));
    };
    let [first, second, third, fourth] = process.context.arguments();
    let number = process.context.call_number();
    let id = process.id;
    let space = &mut process.space;
    Outcome::Return(match number {
        call::EXIT => return Outcome::Exit(first),
        call::SLEEP => return Outcome::Sleep(clock::after(first)),
        call::WRITE => write(space, first, second),
        call::READ => match read(scheduler, index, first, second) {
            Some(result) => result,
            None => return Outcome::Retry(Wait::Keyboard),
        },
        call::SPAWN => {
            let mut buffer = [0; MAX_ARGUMENTS];
            copy_in(space, second, third, &mut buffer).and_then(|arguments| {
                let parent = (fourth == 0).then_some(id);
                Ok(scheduler.spawn(first, arguments, parent)?)
            })
        }
        call::WAIT => match scheduler.collect(id, first) {
            Ok(None) => return Outcome::Retry(Wait::Child(first)),
            Ok(Some(code)) => Ok(code),
            Err(error) => Err(error),
        },
        call::KILL => scheduler.kill(first).map(|()| 0),
        call::FILE_INFO => file_info(space, first, second),
        call::FILE_READ => file_read(space, first, second, third, fourth),
        call::PROCESS_INFO => process_info(scheduler, index, first, second),
        _ => Err(CallError::UNKNOWN_CALL),
    })
}

/// Se comprueba todo antes de escribir nada: una dirección mala no deja medio mensaje.
fn write(space: &UserSpace, start: usize, length: usize) -> Result<usize, CallError> {
    space
        .read(start, length)
        .try_for_each(|chunk| chunk.map(drop))?;
    for chunk in space.read(start, length) {
        console::write(chunk?);
    }
    Ok(length)
}

/// `None` si no hay nada tecleado.
fn read(
    scheduler: &mut Scheduler,
    index: usize,
    start: usize,
    length: usize,
) -> Option<Result<usize, CallError>> {
    let mut buffer = [0; 64];
    let wanted = length.min(buffer.len());
    let available = scheduler.keyboard.peek(&mut buffer[..wanted]);
    if available == 0 && length != 0 {
        return None;
    }
    let process = scheduler.process_mut(index)?;
    let result = process.space.write(start, &buffer[..available]);
    if result.is_ok() {
        scheduler.keyboard.discard(available);
    }
    Some(result.map(|()| available).map_err(CallError::from))
}

fn copy_in<'a>(
    space: &UserSpace,
    start: usize,
    length: usize,
    buffer: &'a mut [u8],
) -> Result<&'a [u8], CallError> {
    let buffer = buffer.get_mut(..length).ok_or(CallError::TOO_LONG)?;
    let mut rest = &mut *buffer;
    for chunk in space.read(start, length) {
        let chunk = chunk?;
        let (place, after) = rest.split_at_mut(chunk.len());
        place.copy_from_slice(chunk);
        rest = after;
    }
    Ok(buffer)
}

fn file_info(space: &mut UserSpace, file: usize, address: usize) -> Result<usize, CallError> {
    let file = files::get(file).ok_or(CallError::NO_SUCH_FILE)?;
    let info = FileInfo {
        name: Name::new(file.name),
        size: file.contents.len() as u64,
    };
    space.write(address, &info.to_bytes())?;
    Ok(0)
}

fn file_read(
    space: &mut UserSpace,
    file: usize,
    offset: usize,
    address: usize,
    length: usize,
) -> Result<usize, CallError> {
    let contents = files::get(file).ok_or(CallError::NO_SUCH_FILE)?.contents;
    let rest = contents.get(offset..).unwrap_or_default();
    let chunk = &rest[..rest.len().min(length)];
    space.write(address, chunk)?;
    Ok(chunk.len())
}

fn process_info(
    scheduler: &mut Scheduler,
    index: usize,
    slot: usize,
    address: usize,
) -> Result<usize, CallError> {
    let mut info = scheduler.info(slot).ok_or(CallError::NO_SUCH_PROCESS)?;
    // Quien pregunta es quien está corriendo.
    if slot == index {
        info.state = ProcessState::Running;
    }
    let process = scheduler
        .process_mut(index)
        .ok_or(CallError::NO_SUCH_PROCESS)?;
    process.space.write(address, &info.to_bytes())?;
    Ok(0)
}
