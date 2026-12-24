use core::mem::ManuallyDrop;

use super::{Entry, INDEX_BITS, MapError, Permissions, Root, Table};
use crate::frames::PAGE_SIZE;
use crate::{layout, plic};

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
            // El puerto serie, el disco y la red, uno detrás de otro.
            (
                layout::UART,
                layout::NETWORK + PAGE_SIZE,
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
        for page in plic::PAGES {
            space.map(page, page + PAGE_SIZE, Permissions::ReadWrite)?;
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

    pub(super) fn table(&self) -> &Table {
        self.0.table()
    }

    pub fn activate(&self) {
        // SAFETY: `new` mapea el núcleo entero en sus direcciones físicas, y la tabla no se
        // libera nunca.
        unsafe { self.0.activate() }
    }
}
