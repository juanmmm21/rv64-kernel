//! Lectura de ejecutables ELF. Todo se comprueba: un fichero roto es un error, nunca un pánico.

use core::fmt;

use crate::paging::Permissions;

const MAGIC: [u8; 4] = *b"\x7fELF";
const CLASS_64: u8 = 2;
const LITTLE_ENDIAN: u8 = 1;
const EXECUTABLE: u16 = 2;
const RISC_V: u16 = 243;
const HEADER_SIZE: usize = 56;
const LOADABLE: u32 = 1;
const FLAG_EXECUTE: u32 = 1;
const FLAG_WRITE: u32 = 2;

#[derive(Clone, Copy, Debug)]
pub enum ElfError {
    Truncated,
    NotAnExecutable,
    WritableCode,
}

impl fmt::Display for ElfError {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(match self {
            ElfError::Truncated => "truncated file",
            ElfError::NotAnExecutable => "not a RISC-V executable",
            ElfError::WritableCode => "asks for memory both writable and executable",
        })
    }
}

/// Un trozo del programa y dónde va.
pub struct Segment<'a> {
    pub address: usize,
    pub data: &'a [u8],
    /// Puede ser mayor que `data`: lo que falta va a cero.
    pub size: usize,
    pub permissions: Permissions,
}

pub struct Executable<'a> {
    file: &'a [u8],
    pub entry: usize,
    headers: usize,
    header_count: usize,
}

impl<'a> Executable<'a> {
    pub fn parse(file: &'a [u8]) -> Result<Executable<'a>, ElfError> {
        if field(file, 0)? != MAGIC
            || field(file, 4)? != [CLASS_64, LITTLE_ENDIAN]
            || u16::from_le_bytes(field(file, 16)?) != EXECUTABLE
            || u16::from_le_bytes(field(file, 18)?) != RISC_V
            || usize::from(u16::from_le_bytes(field(file, 54)?)) != HEADER_SIZE
        {
            return Err(ElfError::NotAnExecutable);
        }
        Ok(Executable {
            file,
            entry: usize::from_le_bytes(field(file, 24)?),
            headers: usize::from_le_bytes(field(file, 32)?),
            header_count: usize::from(u16::from_le_bytes(field(file, 56)?)),
        })
    }

    pub fn segments(&self) -> impl Iterator<Item = Result<Segment<'a>, ElfError>> {
        (0..self.header_count).filter_map(|index| self.segment(index).transpose())
    }

    /// `None` si esa cabecera no describe memoria.
    fn segment(&self, index: usize) -> Result<Option<Segment<'a>>, ElfError> {
        let start = self
            .headers
            .checked_add(index * HEADER_SIZE)
            .ok_or(ElfError::Truncated)?;
        let header: [u8; HEADER_SIZE] = field(self.file, start)?;
        if u32::from_le_bytes(field(&header, 0)?) != LOADABLE {
            return Ok(None);
        }
        let flags = u32::from_le_bytes(field(&header, 4)?);
        let permissions = match (flags & FLAG_WRITE != 0, flags & FLAG_EXECUTE != 0) {
            (true, true) => return Err(ElfError::WritableCode),
            (true, false) => Permissions::ReadWrite,
            (false, true) => Permissions::ReadExecute,
            (false, false) => Permissions::Read,
        };
        let offset = usize::from_le_bytes(field(&header, 8)?);
        let length = usize::from_le_bytes(field(&header, 32)?);
        let size = usize::from_le_bytes(field(&header, 40)?);
        let data = offset
            .checked_add(length)
            .and_then(|end| self.file.get(offset..end))
            .filter(|data| data.len() <= size)
            .ok_or(ElfError::Truncated)?;
        Ok(Some(Segment {
            address: usize::from_le_bytes(field(&header, 16)?),
            data,
            size,
            permissions,
        }))
    }
}

fn field<const N: usize>(bytes: &[u8], offset: usize) -> Result<[u8; N], ElfError> {
    bytes
        .get(offset..)
        .and_then(|rest| rest.first_chunk())
        .copied()
        .ok_or(ElfError::Truncated)
}
