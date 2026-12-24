//! Las llamadas al sistema, desde el lado del núcleo.

mod network;

use abi::{
    CallError, DiskInfo, FOREVER, FileInfo, INPUT_KEYBOARD, INPUT_SOCKET, MAX_ARGUMENTS, MAX_PATH,
    Name, ProcessState, call,
};
use journaled_fs::{BLOCK_SIZE, FileId, Kind};

use crate::files::{self, Files, call_error};
use crate::network::NetworkEvent;
use crate::paging::{BadAddress, UserSpace};
use crate::path::Path;
use crate::process::{Launch, Process, Wait};
use crate::scheduler::Scheduler;
use crate::{clock, console};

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

/// Atiende la llamada que tiene a medias el programa de ese hueco. `waited` es lo que ha estado
/// esperando, si no es la primera vez.
pub fn handle(scheduler: &mut Scheduler, index: usize, waited: Option<Wait>) -> Outcome {
    let Some(process) = scheduler.process_mut(index) else {
        return Outcome::Return(Err(CallError::NO_SUCH_PROCESS));
    };
    let arguments = process.context.arguments();
    let [first, second, third, ..] = arguments;
    let id = process.id;
    Outcome::Return(match process.context.call_number() {
        call::EXIT => return Outcome::Exit(first),
        call::SLEEP => return Outcome::Sleep(clock::after(first)),
        call::READ => match read(scheduler, index, first, second) {
            Some(result) => result,
            None => {
                let until = match waited {
                    Some(Wait::Keyboard(until)) => until,
                    _ => (third != FOREVER).then(|| clock::after(third)),
                };
                if until.is_none_or(|until| clock::now() < until) {
                    return Outcome::Retry(Wait::Keyboard(until));
                }
                Ok(0)
            }
        },
        call::SPAWN => spawn(scheduler, index, arguments),
        call::WAIT => match scheduler.collect(id, first) {
            Ok(None) => return Outcome::Retry(Wait::Child(first)),
            Ok(Some(code)) => Ok(code),
            Err(error) => Err(error),
        },
        call::KILL => scheduler.kill(first).map(|()| 0),
        call::KEEP_CONTROL_C => {
            process.keeps_control_c = first != 0;
            Ok(0)
        }
        call::WAIT_INPUT => match wait_input(scheduler, index, id, arguments, waited) {
            Ok(outcome) => return outcome,
            Err(error) => Err(error),
        },
        number @ call::CONNECT..=call::SOCKET_INFO => {
            return match scheduler.process_and_network(index) {
                Some((process, card)) => network::handle(process, card, number, arguments, waited),
                None => Outcome::Return(Err(CallError::NO_NETWORK)),
            };
        }
        call::PROCESS_INFO => process_info(scheduler, index, first, second),
        call::CLOCK => Ok(clock::now() / clock::TICKS_PER_MILLISECOND),
        number => match scheduler.process_and_files(index) {
            Some((process, files)) => file_call(process, files, number, arguments),
            None => Err(CallError::NO_SUCH_PROCESS),
        },
    })
}

/// Las llamadas que solo tocan ficheros y la memoria del programa.
fn file_call(
    process: &mut Process,
    files: &mut Files,
    number: usize,
    arguments: [usize; 6],
) -> Result<usize, CallError> {
    let [first, second, third, fourth, ..] = arguments;
    let space = &mut process.space;
    let file = files::from_number(first);
    let done = |()| 0;
    match number {
        call::WRITE => match process.output {
            None => write(space, first, second),
            Some(output) => {
                let end = files.metadata(output).map_err(call_error)?.size;
                file_write(space, files, output, end, first, second)
            }
        },
        call::OPEN => {
            let path = path(process, first, second)?;
            let file = files.lookup(path.as_str()).map_err(call_error)?;
            Ok(files::to_number(file))
        }
        call::CREATE => {
            let kind = if third == 0 {
                Kind::File
            } else {
                Kind::Directory
            };
            let path = path(process, first, second)?;
            let file = files.create(path.as_str(), kind).map_err(call_error)?;
            Ok(files::to_number(file))
        }
        call::FILE_INFO => {
            let metadata = files.metadata(file).map_err(call_error)?;
            let info = FileInfo {
                name: Name::default(),
                file: first as u64,
                size: metadata.size,
                is_directory: metadata.kind == Kind::Directory,
            };
            space.write(second, &info.to_bytes())?;
            Ok(0)
        }
        call::FILE_READ => file_read(space, files, file, second as u64, third, fourth),
        call::FILE_WRITE => file_write(space, files, file, second as u64, third, fourth),
        call::RESIZE => files
            .resize(file, second as u64)
            .map(done)
            .map_err(call_error),
        call::REMOVE => {
            let path = path(process, first, second)?;
            files.remove(path.as_str()).map(done).map_err(call_error)
        }
        call::RENAME => {
            let from = path(process, first, second)?;
            let to = path(process, third, fourth)?;
            let renamed = files.rename(from.as_str(), to.as_str());
            renamed.map(done).map_err(call_error)
        }
        call::ENTRY => {
            let Some((entry, next)) = files.entry(file, second).map_err(call_error)? else {
                return Ok(0);
            };
            let info = FileInfo {
                name: Name::new(entry.name.as_str()),
                file: entry.id.to_bits(),
                size: entry.size,
                is_directory: entry.kind == Kind::Directory,
            };
            space.write(third, &info.to_bytes())?;
            Ok(next)
        }
        call::SET_DIRECTORY => {
            let path = path(process, first, second)?;
            let directory = files.lookup(path.as_str()).map_err(call_error)?;
            if files.metadata(directory).map_err(call_error)?.kind != Kind::Directory {
                return Err(CallError::NOT_A_DIRECTORY);
            }
            process.directory = path;
            Ok(0)
        }
        call::DIRECTORY => {
            let path = process.directory.as_str().as_bytes();
            if path.len() > second {
                return Err(CallError::TOO_LONG);
            }
            space.write(first, path)?;
            Ok(path.len())
        }
        call::DISK_INFO => {
            let (blocks, free) = files.space();
            let info = DiskInfo {
                size: u64::from(blocks) * BLOCK_SIZE as u64,
                free: u64::from(free) * BLOCK_SIZE as u64,
            };
            space.write(first, &info.to_bytes())?;
            Ok(0)
        }
        _ => Err(CallError::UNKNOWN_CALL),
    }
}

fn spawn(
    scheduler: &mut Scheduler,
    index: usize,
    arguments: [usize; 6],
) -> Result<usize, CallError> {
    let [path_start, path_length, start, length, background, output] = arguments;
    let (process, files) = scheduler
        .process_and_files(index)
        .ok_or(CallError::NO_SUCH_PROCESS)?;
    let mut buffer = [0; MAX_ARGUMENTS];
    let text = copy_in(&process.space, start, length, &mut buffer)?;
    let path = path(process, path_start, path_length)?;
    let file = files.lookup(path.as_str()).map_err(call_error)?;
    let output = match output {
        0 => process.output,
        number => {
            let output = files::from_number(number);
            // Mejor decirlo ahora que cuando el programa vaya a escribir.
            if files.metadata(output).map_err(call_error)?.kind == Kind::Directory {
                return Err(CallError::IS_A_DIRECTORY);
            }
            Some(output)
        }
    };
    let launch = Launch {
        file,
        name: path.name(),
        arguments: text,
        parent: (background == 0).then_some(process.id),
        directory: process.directory,
        output,
    };
    Ok(scheduler.spawn(&launch)?)
}

/// La ruta que ha dado un programa, entendida desde su carpeta.
fn path(process: &Process, start: usize, length: usize) -> Result<Path, CallError> {
    let mut buffer = [0; MAX_PATH];
    let text = copy_in(&process.space, start, length, &mut buffer)?;
    let text = core::str::from_utf8(text).map_err(|_| CallError::BAD_NAME)?;
    process.directory.join(text)
}

/// Que se pueda leer todo antes de empezar: una dirección mala no deja nada a medias.
fn check_readable(space: &UserSpace, start: usize, length: usize) -> Result<(), BadAddress> {
    space
        .read(start, length)
        .try_for_each(|chunk| chunk.map(drop))
}

fn write(space: &UserSpace, start: usize, length: usize) -> Result<usize, CallError> {
    check_readable(space, start, length)?;
    for chunk in space.read(start, length) {
        console::write(chunk?);
    }
    Ok(length)
}

fn file_write(
    space: &UserSpace,
    files: &mut Files,
    file: FileId,
    offset: u64,
    start: usize,
    length: usize,
) -> Result<usize, CallError> {
    check_readable(space, start, length)?;
    let written = files.write_with(file, offset, length, |done, place| {
        let mut filled = 0;
        // Ya se sabe que se puede leer todo.
        for chunk in space.read(start + done, place.len()).flatten() {
            place[filled..filled + chunk.len()].copy_from_slice(chunk);
            filled += chunk.len();
        }
    });
    written.map(|()| length).map_err(call_error)
}

fn file_read(
    space: &mut UserSpace,
    files: &mut Files,
    file: FileId,
    offset: u64,
    start: usize,
    length: usize,
) -> Result<usize, CallError> {
    let metadata = files.metadata(file).map_err(call_error)?;
    if metadata.kind == Kind::Directory {
        return Err(CallError::IS_A_DIRECTORY);
    }
    let left = metadata.size.saturating_sub(offset);
    let length = length.min(usize::try_from(left).unwrap_or(usize::MAX));
    space.write_with(start, length, |done, place| {
        let read = files.read(file, offset + done as u64, place);
        read.map(drop).map_err(call_error)
    })?;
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

/// Espera al teclado y a una conexión a la vez, y dice cuál de los dos tiene algo.
fn wait_input(
    scheduler: &mut Scheduler,
    index: usize,
    id: usize,
    [socket, milliseconds, ..]: [usize; 6],
    waited: Option<Wait>,
) -> Result<Outcome, CallError> {
    let (_, network) = scheduler
        .process_and_network(index)
        .ok_or(CallError::NO_NETWORK)?;
    let socket = network.socket(socket, id)?;
    let from_network = network.has_happened(NetworkEvent::Readable(socket));
    let mut ready = 0;
    if !scheduler.keyboard.is_empty() {
        ready |= INPUT_KEYBOARD;
    }
    if from_network {
        ready |= INPUT_SOCKET;
    }
    let until = match waited {
        Some(Wait::Input(_, until)) => until,
        _ => (milliseconds != FOREVER).then(|| clock::after(milliseconds)),
    };
    if ready == 0 && until.is_none_or(|until| clock::now() < until) {
        return Ok(Outcome::Retry(Wait::Input(socket, until)));
    }
    Ok(Outcome::Return(Ok(ready)))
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
