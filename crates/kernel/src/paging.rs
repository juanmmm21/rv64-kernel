//! Memoria virtual Sv39: tablas de tres niveles y el espacio de direcciones del núcleo.

use core::fmt;
use core::mem::ManuallyDrop;
use core::ptr;

use crate::csr;
use crate::frames::{Frame, OutOfMemory, PAGE_SIZE};
use crate::layout;

const LEVELS: usize = 3;
const ENTRIES: usize = 512;
const PAGE_BITS: usize = 12;
const INDEX_BITS: usize = 9;
const SATP_SV39: usize = 8 << 60;

/// Lo que se puede hacer con una página. No existe la combinación de escribir y ejecutar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Permissions {
    Read,
    ReadWrite,
    ReadExecute,
}

#[derive(Clone, Copy, Debug)]
pub enum MapError {
    OutOfMemory,
    AlreadyMapped,
}

impl From<OutOfMemory> for MapError {
    fn from(_: OutOfMemory) -> MapError {
        MapError::OutOfMemory
    }
}

impl fmt::Display for MapError {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match self {
            MapError::OutOfMemory => OutOfMemory.fmt(formatter),
            MapError::AlreadyMapped => formatter.write_str("page mapped twice"),
        }
    }
}

#[derive(Clone, Copy)]
#[repr(transparent)]
struct Entry(usize);

impl Entry {
    const VALID: usize = 1 << 0;
    const READ: usize = 1 << 1;
    const WRITE: usize = 1 << 2;
    const EXECUTE: usize = 1 << 3;
    /// Accedida y modificada. Se ponen de antemano porque hay máquinas que, en vez de marcarlas
    /// ellas, lanzan un fallo de página para que lo haga el sistema.
    const USED: usize = 1 << 6 | 1 << 7;
    const NUMBER_SHIFT: usize = 10;
    const NUMBER_MASK: usize = (1 << 44) - 1;

    fn table(frame: Frame) -> Entry {
        Entry::pointing_to(frame.into_address(), 0)
    }

    fn page(address: usize, permissions: Permissions) -> Entry {
        let permissions = match permissions {
            Permissions::Read => Entry::READ,
            Permissions::ReadWrite => Entry::READ | Entry::WRITE,
            Permissions::ReadExecute => Entry::READ | Entry::EXECUTE,
        };
        Entry::pointing_to(address, permissions | Entry::USED)
    }

    fn pointing_to(address: usize, bits: usize) -> Entry {
        Entry((address >> PAGE_BITS) << Entry::NUMBER_SHIFT | bits | Entry::VALID)
    }

    fn is_valid(self) -> bool {
        self.0 & Entry::VALID != 0
    }

    fn is_table(self) -> bool {
        self.is_valid() && self.0 & (Entry::READ | Entry::EXECUTE) == 0
    }

    fn address(self) -> usize {
        (self.0 >> Entry::NUMBER_SHIFT & Entry::NUMBER_MASK) << PAGE_BITS
    }
}

#[repr(C, align(4096))]
struct Table([Entry; ENTRIES]);

impl Table {
    /// La entrada de `address` en el nivel pedido, creando las tablas que falten por el camino.
    fn entry_mut(&mut self, address: usize, level: usize) -> Result<&mut Entry, MapError> {
        let mut table = self;
        for upper in (level + 1..LEVELS).rev() {
            let entry = &mut table.0[index(address, upper)];
            if !entry.is_valid() {
                *entry = Entry::table(Frame::allocate()?);
            }
            if !entry.is_table() {
                return Err(MapError::AlreadyMapped);
            }
            // SAFETY: una entrada de tabla la crea siempre la línea de arriba, con un marco que
            // solo se alcanza desde aquí, y la tabla de partida está prestada en exclusiva.
            table = unsafe { &mut *ptr::with_exposed_provenance_mut(entry.address()) };
        }
        Ok(&mut table.0[index(address, level)])
    }

    fn map(&mut self, address: usize, level: usize, page: Entry) -> Result<(), MapError> {
        let entry = self.entry_mut(address, level)?;
        if entry.is_valid() {
            return Err(MapError::AlreadyMapped);
        }
        *entry = page;
        Ok(())
    }
}

fn index(address: usize, level: usize) -> usize {
    address >> (PAGE_BITS + level * INDEX_BITS) & (ENTRIES - 1)
}

/// La tabla raíz de un espacio de direcciones.
struct Root(Frame);

impl Root {
    fn new() -> Result<Root, OutOfMemory> {
        // Un marco a cero es una tabla sin ninguna entrada válida.
        Frame::allocate().map(Root)
    }

    fn table_mut(&mut self) -> &mut Table {
        // SAFETY: el marco es de esta raíz, mide y se alinea como una tabla, y cualquier contenido
        // es una tabla válida para Rust.
        unsafe { &mut *ptr::with_exposed_provenance_mut(self.0.address()) }
    }

    /// Traduce con esta tabla desde la siguiente instrucción.
    ///
    /// # Safety
    /// Tiene que incluir el núcleo entero en sus direcciones físicas y seguir viva mientras se use.
    unsafe fn activate(&self) {
        // SAFETY: lo garantiza quien llama. `sfence.vma` tira las traducciones anteriores.
        unsafe {
            csr::write!("satp", SATP_SV39 | self.0.address() >> PAGE_BITS);
            core::arch::asm!("sfence.vma", options(nostack));
        }
    }
}

/// El espacio de direcciones del núcleo: cada dirección virtual es la física del mismo número, y
/// cada zona tiene solo los permisos que necesita.
///
/// No se libera nunca: la máquina puede estar traduciendo con él.
pub struct KernelSpace(ManuallyDrop<Root>);

impl KernelSpace {
    pub fn new() -> Result<KernelSpace, MapError> {
        let mut space = KernelSpace(ManuallyDrop::new(Root::new()?));
        let zones = [
            (
                layout::RAM_START,
                layout::text_end(),
                Permissions::ReadExecute,
            ),
            (layout::text_end(), layout::rodata_end(), Permissions::Read),
            (
                layout::rodata_end(),
                layout::stack_guard(),
                Permissions::ReadWrite,
            ),
            // La página de guarda se queda sin mapear: si la pila se desborda, salta un fallo en
            // vez de pisar los datos.
            (
                layout::stack_guard() + PAGE_SIZE,
                layout::RAM_END,
                Permissions::ReadWrite,
            ),
            (
                layout::UART,
                layout::UART + PAGE_SIZE,
                Permissions::ReadWrite,
            ),
            (
                layout::FINISHER,
                layout::FINISHER + PAGE_SIZE,
                Permissions::ReadWrite,
            ),
        ];
        for (start, end, permissions) in zones {
            space.map(start, end, permissions)?;
        }
        Ok(space)
    }

    /// Usa páginas de 2 MiB donde caben: la RAM libre serían 64 tablas de páginas pequeñas.
    fn map(&mut self, start: usize, end: usize, permissions: Permissions) -> Result<(), MapError> {
        const LARGE_PAGE: usize = PAGE_SIZE << INDEX_BITS;
        let mut address = start;
        while address < end {
            let large = address.is_multiple_of(LARGE_PAGE) && end - address >= LARGE_PAGE;
            let (level, size) = if large {
                (1, LARGE_PAGE)
            } else {
                (0, PAGE_SIZE)
            };
            let page = Entry::page(address, permissions);
            self.0.table_mut().map(address, level, page)?;
            address += size;
        }
        Ok(())
    }

    pub fn activate(&self) {
        // SAFETY: `new` mapea el núcleo entero en sus direcciones físicas, y la tabla no se
        // libera nunca.
        unsafe { self.0.activate() }
    }
}
