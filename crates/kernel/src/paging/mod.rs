//! Memoria virtual Sv39: las tablas de tres niveles. Encima están el espacio de direcciones del
//! núcleo y los de los programas.

mod kernel;
mod user;

use core::fmt;
use core::ptr;

use crate::csr;
use crate::frames::{Frame, OutOfMemory};

pub use kernel::KernelSpace;
pub use user::{BadAddress, USER_END, USER_START, UserSpace};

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
    OutsideUserSpace,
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
            MapError::OutsideUserSpace => formatter.write_str("address outside user memory"),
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
    const USER: usize = 1 << 4;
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

    fn for_user(self) -> Entry {
        Entry(self.0 | Entry::USER)
    }

    fn is_user_page(self) -> bool {
        self.is_valid() && self.0 & Entry::USER != 0
    }

    fn is_writable(self) -> bool {
        self.0 & Entry::WRITE != 0
    }

    fn address(self) -> usize {
        (self.0 >> Entry::NUMBER_SHIFT & Entry::NUMBER_MASK) << PAGE_BITS
    }
}

/// La tabla a la que apunta una entrada, si apunta a una.
///
/// # Safety
/// La entrada tiene que ser de un árbol vivo y nadie puede estar cambiándolo mientras se use.
unsafe fn next_table<'a>(entry: Entry) -> Option<&'a Table> {
    // SAFETY: las entradas de tabla solo las crea `Table::entry_mut`, con un marco propio.
    entry
        .is_table()
        .then(|| unsafe { &*ptr::with_exposed_provenance(entry.address()) })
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

    fn address(&self) -> usize {
        self.0.address()
    }

    fn table(&self) -> &Table {
        // SAFETY: como en `table_mut`.
        unsafe { &*ptr::with_exposed_provenance(self.0.address()) }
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
