use core::iter;
use core::ptr;

use super::{Entry, KernelSpace, LEVELS, MapError, Permissions, Root, index, next_table};
use crate::frames::{Frame, PAGE_SIZE};

/// La memoria de un programa es justo una entrada de la tabla raíz: todo lo suyo cuelga de ella y
/// lo demás es del núcleo.
pub const USER_START: usize = 0x4000_0000;
pub const USER_END: usize = 0x8000_0000;

/// El programa ha dado una dirección que no tiene.
#[derive(Clone, Copy, Debug)]
pub struct BadAddress;

/// El espacio de direcciones de un programa. Lleva también el núcleo, que el programa no puede
/// tocar, para que los traps tengan dónde aterrizar. Es dueño de sus páginas.
pub struct UserSpace(Root);

impl UserSpace {
    pub fn new(kernel: &KernelSpace) -> Result<UserSpace, MapError> {
        let mut root = Root::new()?;
        root.table_mut().0 = kernel.table().0;
        Ok(UserSpace(root))
    }

    pub fn map(
        &mut self,
        address: usize,
        frame: Frame,
        permissions: Permissions,
    ) -> Result<(), MapError> {
        if !(USER_START..USER_END).contains(&address) {
            return Err(MapError::OutsideUserSpace);
        }
        let entry = self.0.table_mut().entry_mut(address, 0)?;
        if entry.is_valid() {
            return Err(MapError::AlreadyMapped);
        }
        *entry = Entry::page(frame.into_address(), permissions).for_user();
        Ok(())
    }

    /// La memoria del programa entre `start` y `start + length`, en trozos de como mucho una
    /// página. Se busca en sus tablas, así que una dirección inventada es un error y no un fallo.
    pub fn read(
        &self,
        start: usize,
        length: usize,
    ) -> impl Iterator<Item = Result<&[u8], BadAddress>> {
        let mut address = start;
        let mut left = length;
        iter::from_fn(move || {
            if left == 0 {
                return None;
            }
            let Some(rest) = self.rest_of_page(address) else {
                left = 0;
                return Some(Err(BadAddress));
            };
            let chunk = &rest[..rest.len().min(left)];
            address += chunk.len();
            left -= chunk.len();
            Some(Ok(chunk))
        })
    }

    /// Desde `address` hasta el final de su página.
    fn rest_of_page(&self, address: usize) -> Option<&[u8]> {
        if !(USER_START..USER_END).contains(&address) {
            return None;
        }
        let mut table = self.0.table();
        for level in (1..LEVELS).rev() {
            // SAFETY: el árbol es de este espacio, que está prestado mientras se lee.
            table = unsafe { next_table(table.0[index(address, level)]) }?;
        }
        let entry = table.0[index(address, 0)];
        let offset = address % PAGE_SIZE;
        entry.is_user_page().then(|| {
            let page = ptr::with_exposed_provenance::<[u8; PAGE_SIZE]>(entry.address());
            // SAFETY: el marco es de este espacio y el programa no corre mientras lo hace el
            // núcleo. Cualquier página de usuario se puede leer.
            unsafe { &(&*page)[offset..] }
        })
    }

    /// Traduce con este espacio desde la siguiente instrucción.
    ///
    /// # Safety
    /// Hay que volver al del núcleo antes de soltarlo.
    pub unsafe fn activate(&self) {
        // SAFETY: lleva todo lo del núcleo; el resto lo garantiza quien llama.
        unsafe { self.0.activate() }
    }
}

impl Drop for UserSpace {
    fn drop(&mut self) {
        release(self.0.table().0[index(USER_START, LEVELS - 1)]);
    }
}

/// Devuelve al reparto la página o la tabla de una entrada, con todo lo que cuelga de ella.
fn release(entry: Entry) {
    if !entry.is_valid() {
        return;
    }
    // SAFETY: el espacio se está soltando, así que ya no lo cambia nadie.
    if let Some(table) = unsafe { next_table(entry) } {
        table.0.iter().copied().for_each(release);
    }
    // SAFETY: cada entrada de la parte del programa es dueña de su marco, y no se vuelve a mirar.
    drop(unsafe { Frame::from_address(entry.address()) });
}
