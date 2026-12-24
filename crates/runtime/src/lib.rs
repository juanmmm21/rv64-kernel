//! Lo que comparte cualquier programa de Vitrine: el arranque, las llamadas al sistema y el texto.

#![no_std]

use core::arch::asm;
use core::fmt::{self, Write};
use core::panic::PanicInfo;

use abi::{INPUT_KEYBOARD, INPUT_SOCKET, call};

pub use abi::{
    BadAddress, CallError, DiskInfo, FOREVER, FileInfo, Ipv4Address, KILLED, MAX_PATH, MacAddress,
    Name, NetworkInfo, ProcessInfo, ProcessState, SocketInfo, SocketState,
};

/// Con el que termina un programa que ha entrado en pánico.
const PANICKED: usize = 101;
/// Con el que termina un programa que no puede escribir su salida: el fichero al que va no cabe en
/// el disco, o lo han borrado.
pub const CANNOT_WRITE: usize = 102;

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

fn system_call(number: usize, arguments: [usize; 6]) -> Result<usize, CallError> {
    let [first, second, third, fourth, fifth, sixth] = arguments;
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
            in("a4") fifth,
            in("a5") sixth,
            options(nostack),
        );
    }
    abi::decode(result)
}

/// Llama con los argumentos que haya; el resto van a cero.
fn call<const N: usize>(number: usize, arguments: [usize; N]) -> Result<usize, CallError> {
    let mut all = [0; 6];
    all[..N].copy_from_slice(&arguments);
    system_call(number, all)
}

fn text(text: &str) -> (usize, usize) {
    (text.as_ptr().addr(), text.len())
}

fn place(buffer: &mut [u8]) -> (usize, usize) {
    (buffer.as_mut_ptr().expose_provenance(), buffer.len())
}

pub fn exit(code: usize) -> ! {
    // Solo podría volver si el núcleo no conociera la llamada.
    loop {
        let _ = call(call::EXIT, [code]);
    }
}

pub fn write(bytes: &[u8]) -> Result<usize, CallError> {
    call(call::WRITE, [bytes.as_ptr().addr(), bytes.len()])
}

/// Espera a que se teclee algo. Devuelve cuántos bytes ha dejado al principio de `buffer`.
pub fn read(buffer: &mut [u8]) -> Result<usize, CallError> {
    read_for(buffer, FOREVER)
}

/// Como `read`, pero no espera más de ese tiempo: cero es que no se ha tecleado nada.
pub fn read_for(buffer: &mut [u8], milliseconds: usize) -> Result<usize, CallError> {
    let (address, length) = place(buffer);
    call(call::READ, [address, length, milliseconds])
}

pub fn sleep(milliseconds: usize) -> Result<(), CallError> {
    call(call::SLEEP, [milliseconds]).map(drop)
}

/// Milisegundos desde que se encendió la máquina.
pub fn clock() -> usize {
    call(call::CLOCK, []).unwrap_or_default()
}

/// Cómo arrancar un programa.
#[derive(Clone, Copy, Debug, Default)]
pub struct Launch {
    /// Sin que nadie le espere.
    pub background: bool,
    /// El fichero al que se añade lo que escriba; si no, escribe donde este programa.
    pub output: Option<usize>,
}

pub fn spawn(path: &str, arguments: &str, launch: Launch) -> Result<usize, CallError> {
    let (path, path_length) = text(path);
    let (arguments, arguments_length) = text(arguments);
    let numbers = [
        path,
        path_length,
        arguments,
        arguments_length,
        usize::from(launch.background),
        launch.output.unwrap_or(0),
    ];
    call(call::SPAWN, numbers)
}

pub fn wait(process: usize) -> Result<usize, CallError> {
    call(call::WAIT, [process])
}

pub fn kill(process: usize) -> Result<(), CallError> {
    call(call::KILL, [process]).map(drop)
}

/// Para los programas con algo que perder: Ctrl+C les llega como una tecla más.
pub fn keep_control_c(keep: bool) -> Result<(), CallError> {
    call(call::KEEP_CONTROL_C, [usize::from(keep)]).map(drop)
}

/// Todos los procesos que hay ahora.
pub fn processes() -> impl Iterator<Item = ProcessInfo> {
    (0..)
        .map_while(|slot| {
            let mut bytes = [0; ProcessInfo::SIZE];
            let (address, _) = place(&mut bytes);
            call(call::PROCESS_INFO, [slot, address]).ok()?;
            Some(ProcessInfo::from_bytes(&bytes))
        })
        .filter(|info| info.state != ProcessState::Free)
}

/// El número de un fichero o una carpeta.
pub fn open(path: &str) -> Result<usize, CallError> {
    let (path, length) = text(path);
    call(call::OPEN, [path, length])
}

pub fn create_file(path: &str) -> Result<usize, CallError> {
    let (path, length) = text(path);
    call(call::CREATE, [path, length, 0])
}

pub fn create_directory(path: &str) -> Result<usize, CallError> {
    let (path, length) = text(path);
    call(call::CREATE, [path, length, 1])
}

/// Qué es y cuánto ocupa. El nombre viene vacío.
pub fn file_info(file: usize) -> Result<FileInfo, CallError> {
    let mut bytes = [0; FileInfo::SIZE];
    let (address, _) = place(&mut bytes);
    call(call::FILE_INFO, [file, address])?;
    Ok(FileInfo::from_bytes(&bytes))
}

/// Lee desde `offset`. Devuelve cuántos bytes; cero es el final.
pub fn read_file(file: usize, offset: usize, buffer: &mut [u8]) -> Result<usize, CallError> {
    let (address, length) = place(buffer);
    call(call::FILE_READ, [file, offset, address, length])
}

/// O todo, o nada, aunque se vaya la luz.
pub fn write_file(file: usize, offset: usize, bytes: &[u8]) -> Result<(), CallError> {
    let address = bytes.as_ptr().addr();
    call(call::FILE_WRITE, [file, offset, address, bytes.len()]).map(drop)
}

pub fn resize(file: usize, length: usize) -> Result<(), CallError> {
    call(call::RESIZE, [file, length]).map(drop)
}

/// Borra un fichero o una carpeta vacía.
pub fn remove(path: &str) -> Result<(), CallError> {
    let (path, length) = text(path);
    call(call::REMOVE, [path, length]).map(drop)
}

/// Si hay un fichero en el destino, lo sustituye de golpe.
pub fn rename(from: &str, to: &str) -> Result<(), CallError> {
    let (from, from_length) = text(from);
    let (to, to_length) = text(to);
    call(call::RENAME, [from, from_length, to, to_length]).map(drop)
}

/// Lo que hay en una carpeta. Un error es lo último que da.
pub fn entries(directory: usize) -> impl Iterator<Item = Result<FileInfo, CallError>> {
    let mut position = Some(0);
    core::iter::from_fn(move || {
        let mut bytes = [0; FileInfo::SIZE];
        let (address, _) = place(&mut bytes);
        match call(call::ENTRY, [directory, position?, address]) {
            Ok(0) => None,
            Ok(next) => {
                position = Some(next);
                Some(Ok(FileInfo::from_bytes(&bytes)))
            }
            Err(error) => {
                position = None;
                Some(Err(error))
            }
        }
    })
}

pub fn set_directory(path: &str) -> Result<(), CallError> {
    let (path, length) = text(path);
    call(call::SET_DIRECTORY, [path, length]).map(drop)
}

/// La ruta de la carpeta actual, escrita en `buffer`.
pub fn directory(buffer: &mut [u8; MAX_PATH]) -> Result<&str, CallError> {
    let (address, length) = place(buffer);
    let length = call(call::DIRECTORY, [address, length])?;
    // Las rutas son siempre texto.
    Ok(core::str::from_utf8(&buffer[..length]).unwrap_or_default())
}

pub fn disk_info() -> Result<DiskInfo, CallError> {
    let mut bytes = [0; DiskInfo::SIZE];
    let (address, _) = place(&mut bytes);
    call(call::DISK_INFO, [address])?;
    Ok(DiskInfo::from_bytes(&bytes))
}

/// Habla con otro ordenador. Espera a que conteste.
pub fn connect(address: Ipv4Address, port: u16) -> Result<usize, CallError> {
    call(call::CONNECT, [address.to_bits() as usize, port.into()])
}

/// Se pone a esperar en un puerto.
pub fn listen(port: u16) -> Result<usize, CallError> {
    call(call::LISTEN, [port.into()])
}

/// Espera a que llame alguien.
pub fn accept(listener: usize) -> Result<usize, CallError> {
    call(call::ACCEPT, [listener])
}

/// Lo manda todo, esperando lo que haga falta.
pub fn send(socket: usize, mut bytes: &[u8]) -> Result<(), CallError> {
    while !bytes.is_empty() {
        let count = call(call::SEND, [socket, bytes.as_ptr().addr(), bytes.len()])?;
        bytes = &bytes[count..];
    }
    Ok(())
}

/// Espera a que llegue algo. Cero es que el otro lado ha terminado.
pub fn receive(socket: usize, buffer: &mut [u8]) -> Result<usize, CallError> {
    let (address, length) = place(buffer);
    call(call::RECEIVE, [socket, address, length])
}

pub fn close(socket: usize) -> Result<(), CallError> {
    call(call::CLOSE, [socket]).map(drop)
}

/// Cuánto tarda en volver un mensaje, en microsegundos.
pub fn ping(address: Ipv4Address) -> Result<usize, CallError> {
    call(call::PING, [address.to_bits() as usize])
}

pub fn network_info() -> Result<NetworkInfo, CallError> {
    let mut bytes = [0; NetworkInfo::SIZE];
    let (address, _) = place(&mut bytes);
    call(call::NETWORK_INFO, [address])?;
    NetworkInfo::from_bytes(&bytes).ok_or(CallError::NO_NETWORK)
}

/// Todas las conexiones que hay ahora.
pub fn sockets() -> impl Iterator<Item = SocketInfo> {
    (0..).map_while(|position| {
        let mut bytes = [0; SocketInfo::SIZE];
        let (address, _) = place(&mut bytes);
        call(call::SOCKET_INFO, [position, address]).ok()?;
        Some(SocketInfo::from_bytes(&bytes))
    })
}

/// Lo que tiene algo que leer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Input {
    pub keyboard: bool,
    pub socket: bool,
}

/// Espera a que se teclee algo o llegue algo por la conexión, o llame alguien si es un puerto. Si pasa
/// el tiempo, ninguno de los dos.
pub fn wait_input(socket: usize, milliseconds: usize) -> Result<Input, CallError> {
    let ready = call(call::WAIT_INPUT, [socket, milliseconds])?;
    Ok(Input {
        keyboard: ready & INPUT_KEYBOARD != 0,
        socket: ready & INPUT_SOCKET != 0,
    })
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
    // Si no se puede escribir no queda dónde contarlo: el código de salida habla.
    if output
        .write_fmt(arguments)
        .and_then(|()| output.flush())
        .is_err()
    {
        exit(CANNOT_WRITE);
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
    () => {
        $crate::print(format_args!("\n"))
    };
    ($($argument:tt)*) => {
        $crate::print(format_args!("{}\n", format_args!($($argument)*)))
    };
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    println!("{info}");
    exit(PANICKED)
}
