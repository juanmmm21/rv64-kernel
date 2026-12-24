//! El sistema de ficheros montado, y cómo cuenta sus errores a los programas.

use core::cell::UnsafeCell;
use core::fmt;
use core::sync::atomic::{AtomicBool, Ordering};

use abi::CallError;
use journaled_fs::{Error, FileId, FileSystem, Recovery, Storage};

use crate::disk::Disk;
use crate::virtio::VirtioError;

pub type Files = FileSystem<'static, Disk>;

/// La memoria de trabajo del sistema de ficheros: no cabe en la pila.
struct Workspace {
    storage: UnsafeCell<Storage>,
    taken: AtomicBool,
}

// SAFETY: solo `take_workspace` llega al contenido, y lo entrega una vez.
unsafe impl Sync for Workspace {}

static WORKSPACE: Workspace = Workspace {
    storage: UnsafeCell::new(Storage::new()),
    taken: AtomicBool::new(false),
};

fn take_workspace() -> &'static mut Storage {
    assert!(
        !WORKSPACE.taken.swap(true, Ordering::Relaxed),
        "the disk is already mounted"
    );
    // SAFETY: es la primera vez que se pide, así que no hay otra referencia.
    unsafe { &mut *WORKSPACE.storage.get() }
}

#[derive(Clone, Copy, Debug)]
pub enum MountError {
    Disk(VirtioError),
    Contents(Error),
}

impl fmt::Display for MountError {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match self {
            MountError::Disk(VirtioError::Missing) => formatter.write_str("there is no disk"),
            MountError::Disk(error) => error.fmt(formatter),
            MountError::Contents(error) => error.fmt(formatter),
        }
    }
}

/// Solo puede llamarse una vez.
pub fn mount() -> Result<(Files, Recovery), MountError> {
    let disk = Disk::new().map_err(MountError::Disk)?;
    FileSystem::mount(disk, take_workspace()).map_err(MountError::Contents)
}

/// Lo que se le dice a un programa de un error del sistema de ficheros.
pub fn call_error(error: Error) -> CallError {
    match error {
        Error::Device | Error::NotFormatted | Error::Corrupted | Error::BadSize => {
            CallError::DISK_FAILED
        }
        Error::NoSpace => CallError::NO_SPACE,
        Error::NotFound => CallError::NO_SUCH_FILE,
        Error::AlreadyExists => CallError::ALREADY_EXISTS,
        Error::NotADirectory => CallError::NOT_A_DIRECTORY,
        Error::IsADirectory => CallError::IS_A_DIRECTORY,
        Error::NotEmpty => CallError::NOT_EMPTY,
        Error::BadName => CallError::BAD_NAME,
        Error::FileTooBig => CallError::FILE_TOO_BIG,
        Error::InsideItself => CallError::INSIDE_ITSELF,
    }
}

/// Un fichero, por el número que usan los programas.
pub fn from_number(number: usize) -> FileId {
    FileId::from_bits(number as u64)
}

pub fn to_number(file: FileId) -> usize {
    file.to_bits() as usize
}
