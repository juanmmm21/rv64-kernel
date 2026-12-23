//! Un programa en marcha: su memoria, sus registros y su nombre.

use core::arch::asm;
use core::fmt;

use crate::elf::{ElfError, Executable, Segment};
use crate::frames::{Frame, OutOfMemory, PAGE_SIZE};
use crate::paging::{KernelSpace, MapError, Permissions, USER_END, USER_START, UserSpace};
use crate::trap::{self, Context, Trap};

const STACK_SIZE: usize = 16 * 1024;
const STACK_BOTTOM: usize = USER_END - STACK_SIZE;
/// Entre el programa y su pila queda siempre una página sin mapear.
const PROGRAM_END: usize = STACK_BOTTOM - PAGE_SIZE;

#[derive(Clone, Copy, Debug)]
pub enum LoadError {
    File(ElfError),
    Memory(MapError),
}

impl From<ElfError> for LoadError {
    fn from(error: ElfError) -> LoadError {
        LoadError::File(error)
    }
}

impl From<MapError> for LoadError {
    fn from(error: MapError) -> LoadError {
        LoadError::Memory(error)
    }
}

impl From<OutOfMemory> for LoadError {
    fn from(error: OutOfMemory) -> LoadError {
        LoadError::Memory(error.into())
    }
}

impl fmt::Display for LoadError {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match self {
            LoadError::File(error) => error.fmt(formatter),
            LoadError::Memory(error) => error.fmt(formatter),
        }
    }
}

pub struct Process {
    pub name: &'static str,
    pub context: Context,
    pub space: UserSpace,
}

impl Process {
    pub fn load(
        name: &'static str,
        file: &[u8],
        kernel: &KernelSpace,
    ) -> Result<Process, LoadError> {
        let executable = Executable::parse(file)?;
        let mut space = UserSpace::new(kernel)?;
        for segment in executable.segments() {
            load_segment(&mut space, &segment?)?;
        }
        for page in (STACK_BOTTOM..USER_END).step_by(PAGE_SIZE) {
            space.map(page, Frame::allocate()?, Permissions::ReadWrite)?;
        }
        // SAFETY: solo hace que el procesador vea el código recién escrito.
        unsafe {
            asm!(
                ".option push",
                ".option arch, +zifencei",
                "fence.i",
                ".option pop"
            )
        };
        Ok(Process {
            name,
            context: Context::new(executable.entry, USER_END),
            space,
        })
    }

    /// Sigue ejecutando el programa hasta que necesite al núcleo.
    pub fn run(&mut self, kernel: &KernelSpace) -> Trap {
        // SAFETY: se vuelve al espacio del núcleo antes de devolver el control a nadie que pueda
        // soltar este.
        unsafe { self.space.activate() };
        let trap = trap::enter_user(&mut self.context);
        kernel.activate();
        trap
    }
}

fn load_segment(space: &mut UserSpace, segment: &Segment) -> Result<(), LoadError> {
    let end = segment.address.checked_add(segment.size);
    if segment.address < USER_START || end.is_none_or(|end| end > PROGRAM_END) {
        return Err(MapError::OutsideUserSpace.into());
    }
    let first_page = segment.address - segment.address % PAGE_SIZE;
    for page in (first_page..segment.address + segment.size).step_by(PAGE_SIZE) {
        let mut frame = Frame::allocate()?;
        let start = page.max(segment.address);
        let end = (page + PAGE_SIZE).min(segment.address + segment.data.len());
        if start < end {
            frame.bytes_mut()[start - page..end - page]
                .copy_from_slice(&segment.data[start - segment.address..end - segment.address]);
        }
        space.map(page, frame, segment.permissions)?;
    }
    Ok(())
}
