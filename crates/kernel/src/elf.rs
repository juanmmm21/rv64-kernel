//! Lectura de ejecutables ELF, a trozos y directamente de su fichero. Todo se comprueba: un fichero
//! roto es un error, nunca un pánico.

use core::fmt;

use journaled_fs::{Error, FileId};

use crate::files::Files;
use crate::paging::Permissions;

const MAGIC: [u8; 4] = *b"\x7fELF";
const CLASS_64: u8 = 2;
const LITTLE_ENDIAN: u8 = 1;
const EXECUTABLE: u16 = 2;
const RISC_V: u16 = 243;
const FILE_HEADER_SIZE: usize = 64;
const HEADER_SIZE: usize = 56;
const LOADABLE: u32 = 1;
const FLAG_EXECUTE: u32 = 1;
const FLAG_WRITE: u32 = 2;

#[derive(Clone, Copy, Debug)]
pub enum ElfError {
    Disk(Error),
    Truncated,
    NotAnExecutable,
    WritableCode,
}

impl fmt::Display for ElfError {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(match self {
            ElfError::Disk(error) => return error.fmt(formatter),
            ElfError::Truncated => "truncated file",
            ElfError::NotAnExecutable => "not a RISC-V executable",
            ElfError::WritableCode => "asks for memory both writable and executable",
        })
    }
}

/// Un trozo del programa: de qué parte del fichero sale y dónde va.
pub struct Segment {
    pub address: usize,
    pub offset: u64,
    pub length: usize,
    /// Puede ser mayor que `length`: lo que falta va a cero.
    pub size: usize,
    pub permissions: Permissions,
}

pub struct Executable {
    file: FileId,
    pub entry: usize,
    headers: u64,
    pub header_count: usize,
}

impl Executable {
    pub fn open(files: &mut Files, file: FileId) -> Result<Executable, ElfError> {
        let mut header = [0; FILE_HEADER_SIZE];
        // Lo que no llega ni a tener cabecera no es un programa roto: es otra cosa.
        match read(files, file, 0, &mut header) {
            Err(ElfError::Truncated) => return Err(ElfError::NotAnExecutable),
            result => result?,
        }
        if field(&header, 0) != MAGIC
            || field(&header, 4) != [CLASS_64, LITTLE_ENDIAN]
            || u16::from_le_bytes(field(&header, 16)) != EXECUTABLE
            || u16::from_le_bytes(field(&header, 18)) != RISC_V
            || usize::from(u16::from_le_bytes(field(&header, 54))) != HEADER_SIZE
        {
            return Err(ElfError::NotAnExecutable);
        }
        Ok(Executable {
            file,
            entry: usize::from_le_bytes(field(&header, 24)),
            headers: u64::from_le_bytes(field(&header, 32)),
            header_count: usize::from(u16::from_le_bytes(field(&header, 56))),
        })
    }

    /// `None` si esa cabecera no describe memoria.
    pub fn segment(&self, files: &mut Files, index: usize) -> Result<Option<Segment>, ElfError> {
        let mut header = [0; HEADER_SIZE];
        let start = self.headers.checked_add((index * HEADER_SIZE) as u64);
        let start = start.ok_or(ElfError::Truncated)?;
        read(files, self.file, start, &mut header)?;
        if u32::from_le_bytes(field(&header, 0)) != LOADABLE {
            return Ok(None);
        }
        let flags = u32::from_le_bytes(field(&header, 4));
        let permissions = match (flags & FLAG_WRITE != 0, flags & FLAG_EXECUTE != 0) {
            (true, true) => return Err(ElfError::WritableCode),
            (true, false) => Permissions::ReadWrite,
            (false, true) => Permissions::ReadExecute,
            (false, false) => Permissions::Read,
        };
        let segment = Segment {
            address: usize::from_le_bytes(field(&header, 16)),
            offset: u64::from_le_bytes(field(&header, 8)),
            length: usize::from_le_bytes(field(&header, 32)),
            size: usize::from_le_bytes(field(&header, 40)),
            permissions,
        };
        let end = segment.offset.checked_add(segment.length as u64);
        let file_size = files.metadata(self.file).map_err(ElfError::Disk)?.size;
        if segment.length > segment.size || end.is_none_or(|end| end > file_size) {
            return Err(ElfError::Truncated);
        }
        Ok(Some(segment))
    }

    /// Lee una parte de un trozo.
    pub fn read(
        &self,
        files: &mut Files,
        segment: &Segment,
        offset: usize,
        place: &mut [u8],
    ) -> Result<(), ElfError> {
        read(files, self.file, segment.offset + offset as u64, place)
    }
}

fn read(files: &mut Files, file: FileId, offset: u64, place: &mut [u8]) -> Result<(), ElfError> {
    match files.read(file, offset, place) {
        Ok(length) if length == place.len() => Ok(()),
        Ok(_) => Err(ElfError::Truncated),
        Err(error) => Err(ElfError::Disk(error)),
    }
}

/// Los `N` bytes que hay en `offset`. Solo se usa con posiciones que caben en su cabecera.
fn field<const N: usize>(bytes: &[u8], offset: usize) -> [u8; N] {
    let mut copy = [0; N];
    copy.copy_from_slice(&bytes[offset..offset + N]);
    copy
}
