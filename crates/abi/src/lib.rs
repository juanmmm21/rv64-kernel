//! Lo que acuerdan el núcleo y los programas para hablarse.
//!
//! El programa pone el número de la llamada en `a7`, los argumentos desde `a0` y ejecuta `ecall`.
//! El resultado vuelve en `a0`; los últimos valores posibles son errores.

#![no_std]

use core::fmt;

mod info;

pub use info::{
    DiskInfo, FileInfo, Name, NetworkInfo, ProcessInfo, ProcessState, SocketInfo, SocketState,
};
pub use tcpip::{BadAddress, Ipv4Address, MAX_SOCKETS, MacAddress};

/// Llamadas al sistema. Un texto son siempre dos argumentos: dónde empieza y cuántos bytes ocupa.
pub mod call {
    /// `exit(code)`: termina el programa.
    pub const EXIT: usize = 1;
    /// `write(text)`: escribe en la salida del programa, que es la terminal o un fichero, y
    /// devuelve cuántos bytes. O todos, o ninguno.
    pub const WRITE: usize = 2;
    /// `read(address, length, milliseconds)`: espera a que haya algo tecleado, como mucho ese
    /// tiempo, y devuelve cuántos bytes. `FOREVER` es sin límite.
    pub const READ: usize = 3;
    /// `sleep(milliseconds)`.
    pub const SLEEP: usize = 4;
    /// `spawn(path, arguments, background, output)`: arranca un programa y devuelve su número. A los
    /// de segundo plano no se les puede esperar. `output` es el fichero al que se añade lo que
    /// escriba, o cero para que escriba donde su padre.
    pub const SPAWN: usize = 5;
    /// `wait(process)`: espera a que termine un hijo y devuelve su código de salida.
    pub const WAIT: usize = 6;
    /// `kill(process)`.
    pub const KILL: usize = 7;
    /// `process_info(slot, address)`: escribe un `ProcessInfo`, vacío si el hueco está libre.
    pub const PROCESS_INFO: usize = 8;
    /// `clock()`: milisegundos desde que se encendió la máquina.
    pub const CLOCK: usize = 9;
    /// `open(path)`: devuelve el número de un fichero o una carpeta. No hay que cerrarlo; deja de
    /// valer cuando se borra.
    pub const OPEN: usize = 10;
    /// `create(path, directory)`: crea un fichero vacío, o una carpeta, y devuelve su número.
    pub const CREATE: usize = 11;
    /// `file_info(file, address)`: escribe un `FileInfo` sin nombre.
    pub const FILE_INFO: usize = 12;
    /// `file_read(file, offset, address, length)`: devuelve cuántos bytes; cero es el final.
    pub const FILE_READ: usize = 13;
    /// `file_write(file, offset, address, length)`: o todo, o nada, aunque se vaya la luz.
    pub const FILE_WRITE: usize = 14;
    /// `resize(file, length)`.
    pub const RESIZE: usize = 15;
    /// `remove(path)`: un fichero o una carpeta vacía.
    pub const REMOVE: usize = 16;
    /// `rename(from, to)`: si hay un fichero en el destino, lo sustituye de golpe.
    pub const RENAME: usize = 17;
    /// `entry(directory, position, address)`: escribe el `FileInfo` de lo primero que haya desde esa
    /// posición y devuelve desde dónde seguir. Se empieza por cero, y cero es que no queda nada.
    pub const ENTRY: usize = 18;
    /// `set_directory(path)`: desde dónde se entienden las rutas que no empiezan por `/`.
    pub const SET_DIRECTORY: usize = 19;
    /// `directory(address, length)`: escribe la ruta de la carpeta actual y devuelve cuánto ocupa.
    pub const DIRECTORY: usize = 20;
    /// `disk_info(address)`: escribe un `DiskInfo`.
    pub const DISK_INFO: usize = 21;
    /// `keep_control_c(keep)`: con algo distinto de cero, Ctrl+C le llega al programa como una
    /// tecla más en vez de terminarlo.
    pub const KEEP_CONTROL_C: usize = 22;

    /// `connect(address, port)`: habla con otro ordenador. Espera a que conteste y devuelve el
    /// número de la conexión, que se cierra sola cuando termina el programa.
    pub const CONNECT: usize = 23;
    /// `listen(port)`: se pone a esperar en un puerto y devuelve su número.
    pub const LISTEN: usize = 24;
    /// `accept(listener)`: espera a que llame alguien y devuelve la conexión.
    pub const ACCEPT: usize = 25;
    /// `send(socket, address, length)`: espera a que quepa algo y devuelve cuánto ha cabido.
    pub const SEND: usize = 26;
    /// `receive(socket, address, length)`: espera a que llegue algo y devuelve cuánto; cero es que
    /// el otro lado ha terminado.
    pub const RECEIVE: usize = 27;
    /// `close(socket)`: lo que falte por mandar sale igual.
    pub const CLOSE: usize = 28;
    /// `ping(address)`: devuelve cuánto tarda en volver, en microsegundos.
    pub const PING: usize = 29;
    /// `network_info(address)`: escribe un `NetworkInfo`.
    pub const NETWORK_INFO: usize = 30;
    /// `socket_info(position, address)`: escribe un `SocketInfo`, desde la posición cero hasta que
    /// no hay más.
    pub const SOCKET_INFO: usize = 31;
    /// `wait_input(socket, milliseconds)`: espera a que se teclee algo o llegue algo por la conexión
    /// y dice cuál, con `INPUT_KEYBOARD` e `INPUT_SOCKET`. Cero es que ha pasado el tiempo.
    pub const WAIT_INPUT: usize = 32;

    pub const NAMES: [&str; 32] = [
        "exit",
        "write",
        "read",
        "sleep",
        "spawn",
        "wait",
        "kill",
        "process_info",
        "clock",
        "open",
        "create",
        "file_info",
        "file_read",
        "file_write",
        "resize",
        "remove",
        "rename",
        "entry",
        "set_directory",
        "directory",
        "disk_info",
        "keep_control_c",
        "connect",
        "listen",
        "accept",
        "send",
        "receive",
        "close",
        "ping",
        "network_info",
        "socket_info",
        "wait_input",
    ];
}

/// Para `read` y `wait_input`: sin límite de tiempo.
pub const FOREVER: usize = usize::MAX;
/// Lo que contesta `wait_input`, sumado si son los dos.
pub const INPUT_KEYBOARD: usize = 1;
pub const INPUT_SOCKET: usize = 2;
/// Código de salida de un programa que no ha terminado por su cuenta.
pub const KILLED: usize = 137;
/// Procesos que caben a la vez.
pub const MAX_PROCESSES: usize = 16;
/// Lo más largo que puede ser el texto de los argumentos.
pub const MAX_ARGUMENTS: usize = 128;
/// Lo más larga que puede ser una ruta completa.
pub const MAX_PATH: usize = 128;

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
    pub const ALREADY_EXISTS: CallError = CallError(10);
    pub const NOT_A_DIRECTORY: CallError = CallError(11);
    pub const IS_A_DIRECTORY: CallError = CallError(12);
    pub const NOT_EMPTY: CallError = CallError(13);
    pub const BAD_NAME: CallError = CallError(14);
    pub const NO_SPACE: CallError = CallError(15);
    pub const FILE_TOO_BIG: CallError = CallError(16);
    /// Una carpeta no cabe dentro de sí misma.
    pub const INSIDE_ITSELF: CallError = CallError(17);
    /// El disco falla o lo que hay en él no tiene sentido.
    pub const DISK_FAILED: CallError = CallError(18);
    pub const NO_NETWORK: CallError = CallError(19);
    pub const NO_SUCH_SOCKET: CallError = CallError(20);
    /// Nadie espera en ese puerto.
    pub const REFUSED: CallError = CallError(21);
    pub const TIMED_OUT: CallError = CallError(22);
    pub const CONNECTION_LOST: CallError = CallError(23);
    pub const PORT_IN_USE: CallError = CallError(24);
    pub const TOO_MANY_SOCKETS: CallError = CallError(25);
    /// No hay ningún ordenador con esa dirección.
    pub const UNREACHABLE: CallError = CallError(26);
    pub const BAD_PORT: CallError = CallError(27);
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
            CallError::ALREADY_EXISTS => "already exists",
            CallError::NOT_A_DIRECTORY => "not a directory",
            CallError::IS_A_DIRECTORY => "is a directory",
            CallError::NOT_EMPTY => "directory not empty",
            CallError::BAD_NAME => "bad name",
            CallError::NO_SPACE => "no space left on the disk",
            CallError::FILE_TOO_BIG => "file too big",
            CallError::INSIDE_ITSELF => "cannot go inside itself",
            CallError::DISK_FAILED => "the disk failed",
            CallError::NO_NETWORK => "there is no network card",
            CallError::NO_SUCH_SOCKET => "no such connection",
            CallError::REFUSED => "nobody is listening there",
            CallError::TIMED_OUT => "no answer",
            CallError::CONNECTION_LOST => "connection lost",
            CallError::PORT_IN_USE => "port already in use",
            CallError::TOO_MANY_SOCKETS => "too many connections",
            CallError::UNREACHABLE => "no computer has that address",
            CallError::BAD_PORT => "bad port",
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
            Err(CallError::BAD_PORT),
        ] {
            assert_eq!(decode(encode(result)), result);
        }
    }
}
