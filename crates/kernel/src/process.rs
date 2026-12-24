//! Un programa en marcha: su memoria, sus registros y lo que espera.

use core::arch::asm;
use core::fmt;

use abi::{Name, ProcessInfo, ProcessState};
use journaled_fs::FileId;
use tcpip::SocketId;

use crate::clock;
use crate::elf::{ElfError, Executable, Segment};
use crate::files::Files;
use crate::frames::{Frame, OutOfMemory, PAGE_SIZE};
use crate::network::NetworkEvent;
use crate::paging::{KernelSpace, MapError, Permissions, USER_END, USER_START, UserSpace};
use crate::path::Path;
use crate::trap::{self, Context, Trap};

/// De sobra para un programa con funciones que se llaman a sí mismas, como el compilador de C.
const STACK_SIZE: usize = 64 * 1024;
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

/// Qué tiene que pasar para que un programa siga.
#[derive(Clone, Copy, Debug)]
pub enum Wait {
    /// Que llegue esa hora.
    Until(usize),
    /// Que se teclee algo, o que llegue esa hora si hay prisa.
    Keyboard(Option<usize>),
    /// Que termine ese hijo.
    Child(usize),
    Network(NetworkEvent),
    /// Que se teclee algo o llegue algo por esa conexión, o que llegue esa hora si hay prisa.
    Input(SocketId, Option<usize>),
}

pub struct Process {
    pub id: usize,
    pub parent: Option<usize>,
    pub context: Context,
    pub space: UserSpace,
    pub wait: Option<Wait>,
    /// Desde dónde se entienden sus rutas.
    pub directory: Path,
    /// El fichero al que va lo que escribe; si no hay, a la terminal.
    pub output: Option<FileId>,
    /// Ctrl+C es para él una tecla más.
    pub keeps_control_c: bool,
    pub name: Name,
    cpu_ticks: usize,
}

/// Lo que hace falta para arrancar un programa.
pub struct Launch<'a> {
    pub file: FileId,
    pub name: Name,
    pub arguments: &'a [u8],
    pub parent: Option<usize>,
    pub directory: Path,
    pub output: Option<FileId>,
}

impl Process {
    pub fn load(
        id: usize,
        launch: &Launch,
        files: &mut Files,
        kernel: &KernelSpace,
    ) -> Result<Process, LoadError> {
        let arguments = launch.arguments;
        let executable = Executable::open(files, launch.file)?;
        let mut space = UserSpace::new(kernel)?;
        for index in 0..executable.header_count {
            if let Some(segment) = executable.segment(files, index)? {
                load_segment(&mut space, files, &executable, &segment)?;
            }
        }
        for page in (STACK_BOTTOM..USER_END).step_by(PAGE_SIZE) {
            space.map(page, Frame::allocate()?, Permissions::ReadWrite)?;
        }
        // Los argumentos ocupan el fondo de la pila, que tiene que quedar alineada a 16 bytes.
        let stack = (USER_END - arguments.len()) & !15;
        space
            .write(stack, arguments)
            .map_err(|_| MapError::OutsideUserSpace)?;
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
            id,
            parent: launch.parent,
            context: Context::new(executable.entry, stack, [stack, arguments.len()]),
            space,
            wait: None,
            directory: launch.directory,
            keeps_control_c: false,
            output: launch.output,
            name: launch.name,
            cpu_ticks: 0,
        })
    }

    /// Sigue ejecutando el programa hasta que necesite al núcleo.
    pub fn run(&mut self, kernel: &KernelSpace) -> Trap {
        let start = clock::now();
        // SAFETY: se vuelve al espacio del núcleo antes de devolver el control a nadie que pueda
        // soltar este.
        unsafe { self.space.activate() };
        let trap = trap::enter_user(&mut self.context);
        kernel.activate();
        self.cpu_ticks += clock::now() - start;
        trap
    }

    pub fn info(&self) -> ProcessInfo {
        ProcessInfo {
            name: self.name,
            id: self.id as u64,
            parent: self.parent.unwrap_or(0) as u64,
            state: match self.wait {
                None => ProcessState::Ready,
                Some(Wait::Until(_)) => ProcessState::Sleeping,
                Some(Wait::Keyboard(_) | Wait::Input(..)) => ProcessState::Reading,
                Some(Wait::Child(_)) => ProcessState::Waiting,
                Some(Wait::Network(_)) => ProcessState::Networking,
            },
            pages: self.space.pages() as u64,
            cpu_ticks: self.cpu_ticks as u64,
            page_table: self.space.root() as u64,
        }
    }
}

fn load_segment(
    space: &mut UserSpace,
    files: &mut Files,
    executable: &Executable,
    segment: &Segment,
) -> Result<(), LoadError> {
    let end = segment.address.checked_add(segment.size);
    if segment.address < USER_START || end.is_none_or(|end| end > PROGRAM_END) {
        return Err(MapError::OutsideUserSpace.into());
    }
    let first_page = segment.address - segment.address % PAGE_SIZE;
    for page in (first_page..segment.address + segment.size).step_by(PAGE_SIZE) {
        let mut frame = Frame::allocate()?;
        let start = page.max(segment.address);
        let end = (page + PAGE_SIZE).min(segment.address + segment.length);
        if start < end {
            let place = &mut frame.bytes_mut()[start - page..end - page];
            executable.read(files, segment, start - segment.address, place)?;
        }
        space.map(page, frame, segment.permissions)?;
    }
    Ok(())
}
