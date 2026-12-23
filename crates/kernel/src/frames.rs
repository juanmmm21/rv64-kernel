//! Reparto de la memoria física en marcos de 4 KiB.

use core::fmt;
use core::mem::ManuallyDrop;
use core::ptr;

use crate::global::Global;
use crate::layout;

pub const PAGE_SIZE: usize = 4096;

#[derive(Clone, Copy, Debug)]
pub struct OutOfMemory;

impl fmt::Display for OutOfMemory {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("out of memory")
    }
}

struct Allocator {
    /// Primer marco devuelto; cada uno guarda en sus primeros bytes la dirección del siguiente, y
    /// cero es el final.
    returned: usize,
    /// Desde aquí hasta el final de la RAM no se ha usado nada. Así el arranque no tiene que
    /// recorrer toda la memoria para montar la lista.
    untouched: usize,
    free: usize,
}

static ALLOCATOR: Global<Allocator> = Global::new(Allocator {
    returned: 0,
    untouched: layout::RAM_END,
    free: 0,
});

/// Pone a repartir la memoria que hay detrás del núcleo. Solo puede llamarse una vez.
pub fn init() {
    ALLOCATOR.with(|allocator| {
        assert!(
            allocator.free == 0,
            "the frame allocator is already running"
        );
        allocator.untouched = layout::kernel_end();
        allocator.free = (layout::RAM_END - allocator.untouched) / PAGE_SIZE;
    });
}

pub fn free_bytes() -> usize {
    ALLOCATOR.with(|allocator| allocator.free * PAGE_SIZE)
}

/// Un marco con dueño: al soltarlo vuelve al reparto.
pub struct Frame {
    address: usize,
}

impl Frame {
    /// Siempre a cero: nadie ve lo que dejó el dueño anterior.
    pub fn allocate() -> Result<Frame, OutOfMemory> {
        let address = ALLOCATOR.with(|allocator| {
            let address = if allocator.returned != 0 {
                let address = allocator.returned;
                // SAFETY: está en la lista, así que no tiene dueño y empieza por el siguiente.
                allocator.returned =
                    unsafe { ptr::with_exposed_provenance::<usize>(address).read() };
                address
            } else if allocator.untouched < layout::RAM_END {
                let address = allocator.untouched;
                allocator.untouched += PAGE_SIZE;
                address
            } else {
                return Err(OutOfMemory);
            };
            allocator.free -= 1;
            Ok(address)
        })?;
        let mut frame = Frame { address };
        frame.bytes_mut().fill(0);
        Ok(frame)
    }

    /// Recupera un marco entregado con `into_address`.
    ///
    /// # Safety
    /// La dirección tiene que venir de `into_address` y no haberse recuperado ya.
    pub unsafe fn from_address(address: usize) -> Frame {
        Frame { address }
    }

    /// Entrega el marco a quien guarde su dirección, que pasa a ser responsable de devolverlo.
    pub fn into_address(self) -> usize {
        ManuallyDrop::new(self).address
    }

    pub fn address(&self) -> usize {
        self.address
    }

    pub fn bytes_mut(&mut self) -> &mut [u8; PAGE_SIZE] {
        // SAFETY: el marco es RAM, en la misma dirección con paginación y sin ella, y tiene un
        // solo dueño.
        unsafe { &mut *ptr::with_exposed_provenance_mut(self.address) }
    }
}

impl Drop for Frame {
    fn drop(&mut self) {
        ALLOCATOR.with(|allocator| {
            // SAFETY: el dueño lo está soltando, así que ya no lo usa nadie.
            unsafe {
                ptr::with_exposed_provenance_mut::<usize>(self.address).write(allocator.returned);
            }
            allocator.returned = self.address;
            allocator.free += 1;
        });
    }
}
