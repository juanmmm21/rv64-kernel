//! Lo que tienen en común los dispositivos virtio por MMIO: cómo se encienden y sus colas.
//!
//! En una cola, el núcleo ofrece trozos de memoria y el dispositivo los devuelve cuando ha acabado
//! con ellos.

use core::fmt;
use core::ptr;
use core::sync::atomic::{Ordering, fence};

use crate::frames::{Frame, OutOfMemory, PAGE_SIZE};

const MAGIC_VALUE: usize = 0x000;
const VERSION: usize = 0x004;
const DEVICE_ID: usize = 0x008;
const DEVICE_FEATURES: usize = 0x010;
const DEVICE_FEATURES_SELECT: usize = 0x014;
const DRIVER_FEATURES: usize = 0x020;
const DRIVER_FEATURES_SELECT: usize = 0x024;
const QUEUE_SELECT: usize = 0x030;
const QUEUE_SIZE_MAX: usize = 0x034;
const QUEUE_SIZE: usize = 0x038;
const QUEUE_READY: usize = 0x044;
const QUEUE_NOTIFY: usize = 0x050;
const INTERRUPT_STATUS: usize = 0x060;
const INTERRUPT_ACKNOWLEDGE: usize = 0x064;
const STATUS: usize = 0x070;
const DESCRIPTORS_ADDRESS: usize = 0x080;
const AVAILABLE_ADDRESS: usize = 0x090;
const USED_ADDRESS: usize = 0x0a0;
const CONFIGURATION: usize = 0x100;

const MAGIC: u32 = u32::from_le_bytes(*b"virt");
/// Bit 32, así que es el primero de la segunda mitad.
const FEATURE_VERSION_1: u32 = 1;

const STATUS_ACKNOWLEDGE: u32 = 1;
const STATUS_DRIVER: u32 = 2;
const STATUS_DRIVER_OK: u32 = 4;
const STATUS_FEATURES_OK: u32 = 8;
const STATUS_NEEDS_RESET: u32 = 64;

const DESCRIPTOR_NEXT: u16 = 1;
const DESCRIPTOR_WRITE: u16 = 2;
const NO_INTERRUPT: u16 = 1;

#[derive(Clone, Copy, Debug)]
pub enum VirtioError {
    Missing,
    Unsupported,
    OutOfMemory,
}

impl From<OutOfMemory> for VirtioError {
    fn from(_: OutOfMemory) -> VirtioError {
        VirtioError::OutOfMemory
    }
}

impl fmt::Display for VirtioError {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(match self {
            VirtioError::Missing => "it is not there",
            VirtioError::Unsupported => "it is not of a known kind",
            VirtioError::OutOfMemory => "out of memory",
        })
    }
}

/// Una ranura de la placa con un dispositivo dentro.
#[derive(Clone, Copy)]
pub struct Device {
    base: usize,
}

impl Device {
    /// El que hay en esa ranura, si es de la clase `kind` y sabe hacer todo lo de `features`. Queda
    /// a falta de sus colas y de `start`.
    pub fn find(base: usize, kind: u32, features: u32) -> Result<Device, VirtioError> {
        let device = Device { base };
        if device.read(MAGIC_VALUE) != MAGIC || device.read(DEVICE_ID) != kind {
            return Err(VirtioError::Missing);
        }
        if device.read(VERSION) != 2 {
            return Err(VirtioError::Unsupported);
        }
        device.write(STATUS, 0);
        device.advance(STATUS_ACKNOWLEDGE);
        device.advance(STATUS_DRIVER);
        for (half, wanted) in [(0, features), (1, FEATURE_VERSION_1)] {
            device.write(DEVICE_FEATURES_SELECT, half);
            if device.read(DEVICE_FEATURES) & wanted != wanted {
                return Err(VirtioError::Unsupported);
            }
            device.write(DRIVER_FEATURES_SELECT, half);
            device.write(DRIVER_FEATURES, wanted);
        }
        device.advance(STATUS_FEATURES_OK);
        if device.read(STATUS) & STATUS_FEATURES_OK == 0 {
            return Err(VirtioError::Unsupported);
        }
        Ok(device)
    }

    /// Lo pone en marcha, con las colas ya montadas.
    pub fn start(&self) {
        self.advance(STATUS_DRIVER_OK);
    }

    pub fn is_broken(&self) -> bool {
        self.read(STATUS) & STATUS_NEEDS_RESET != 0
    }

    /// Le quita la razón para interrumpir. Hay que mirar las colas después, no antes.
    pub fn acknowledge(&self) {
        let reasons = self.read(INTERRUPT_STATUS);
        if reasons != 0 {
            self.write(INTERRUPT_ACKNOWLEDGE, reasons);
        }
    }

    /// Lo que cuenta de sí mismo, de cuatro en cuatro bytes.
    pub fn configuration(&self, offset: usize) -> u32 {
        self.read(CONFIGURATION + offset)
    }

    fn advance(&self, bit: u32) {
        self.write(STATUS, self.read(STATUS) | bit);
    }

    fn register(&self, offset: usize) -> *mut u32 {
        ptr::with_exposed_provenance_mut(self.base + offset)
    }

    fn read(&self, offset: usize) -> u32 {
        // SAFETY: la ranura existe en las dos máquinas, aunque no haya nada en ella.
        unsafe { self.register(offset).read_volatile() }
    }

    fn write(&self, offset: usize, value: u32) {
        // SAFETY: como en `read`.
        unsafe { self.register(offset).write_volatile(value) }
    }
}

#[repr(C)]
struct Descriptor {
    address: u64,
    length: u32,
    flags: u16,
    next: u16,
}

#[repr(C)]
struct Available<const LENGTH: usize> {
    flags: u16,
    index: u16,
    ring: [u16; LENGTH],
}

#[repr(C, align(4))]
struct Used<const LENGTH: usize> {
    flags: u16,
    index: u16,
    ring: [(u32, u32); LENGTH],
}

#[repr(C, align(16))]
struct Rings<const LENGTH: usize> {
    descriptors: [Descriptor; LENGTH],
    available: Available<LENGTH>,
    used: Used<LENGTH>,
}

/// Un trozo de memoria que se le da al dispositivo, para que lo lea o para que lo escriba.
#[derive(Clone, Copy)]
pub struct Buffer {
    pub address: usize,
    pub length: usize,
    pub is_incoming: bool,
}

pub struct Queue<const LENGTH: usize> {
    device: Device,
    number: u32,
    /// No se devuelve nunca: el dispositivo escribe en ella hasta que se apaga la máquina.
    page: usize,
    offered: u16,
    returned: u16,
}

impl<const LENGTH: usize> Queue<LENGTH> {
    /// Las colas ocupan la primera mitad de su página.
    const HALF: usize = PAGE_SIZE / 2;

    pub fn new(
        device: Device,
        number: u32,
        interrupts: bool,
    ) -> Result<Queue<LENGTH>, VirtioError> {
        const { assert!(size_of::<Rings<LENGTH>>() <= Self::HALF && LENGTH.is_power_of_two()) };
        device.write(QUEUE_SELECT, number);
        if device.read(QUEUE_SIZE_MAX) < LENGTH as u32 {
            return Err(VirtioError::Unsupported);
        }
        let queue = Queue {
            device,
            number,
            page: Frame::allocate()?.into_address(),
            offered: 0,
            returned: 0,
        };
        let rings = queue.rings();
        device.write(QUEUE_SIZE, LENGTH as u32);
        // SAFETY: solo se calculan direcciones dentro de la página de la cola.
        let addresses = unsafe {
            [
                (
                    DESCRIPTORS_ADDRESS,
                    (&raw const (*rings).descriptors).addr(),
                ),
                (AVAILABLE_ADDRESS, (&raw const (*rings).available).addr()),
                (USED_ADDRESS, (&raw const (*rings).used).addr()),
            ]
        };
        for (register, address) in addresses {
            device.write(register, address as u32);
            device.write(register + 4, (address >> 32) as u32);
        }
        if !interrupts {
            // SAFETY: la página es de esta cola, que el dispositivo aún no está usando.
            unsafe { (&raw mut (*rings).available.flags).write_volatile(NO_INTERRUPT) };
        }
        device.write(QUEUE_READY, 1);
        Ok(queue)
    }

    /// La otra mitad de la página, para quien necesite un poco de memoria que compartir.
    pub fn spare_room(&self) -> usize {
        self.page + Self::HALF
    }

    fn rings(&self) -> *mut Rings<LENGTH> {
        ptr::with_exposed_provenance_mut(self.page)
    }

    /// Ofrece `buffers`, uno detrás de otro, como una sola petición. Ocupan los descriptores desde
    /// `first`, que no pueden estar en uso.
    pub fn offer(&mut self, first: usize, buffers: impl ExactSizeIterator<Item = Buffer>) {
        let rings = self.rings();
        let count = buffers.len();
        assert!(
            count > 0 && first + count <= LENGTH,
            "a request that does not fit"
        );
        for (index, buffer) in (first..).zip(buffers) {
            let more = index + 1 < first + count;
            let descriptor = Descriptor {
                address: buffer.address as u64,
                length: buffer.length as u32,
                flags: if buffer.is_incoming {
                    DESCRIPTOR_WRITE
                } else {
                    0
                } | if more { DESCRIPTOR_NEXT } else { 0 },
                next: index as u16 + 1,
            };
            // SAFETY: la página es de esta cola y el índice cabe. Va todo volátil porque también la
            // lee y la escribe el dispositivo.
            unsafe { (&raw mut (*rings).descriptors[index]).write_volatile(descriptor) };
        }
        let slot = usize::from(self.offered) % LENGTH;
        self.offered = self.offered.wrapping_add(1);
        // SAFETY: como arriba.
        unsafe {
            (&raw mut (*rings).available.ring[slot]).write_volatile(first as u16);
            // El dispositivo no puede ver el aviso antes que la petición.
            fence(Ordering::SeqCst);
            (&raw mut (*rings).available.index).write_volatile(self.offered);
        }
        fence(Ordering::SeqCst);
        self.device.write(QUEUE_NOTIFY, self.number);
    }

    /// La siguiente petición acabada: su primer descriptor y cuánto ha escrito el dispositivo.
    pub fn take(&mut self) -> Option<(usize, usize)> {
        let rings = self.rings();
        // SAFETY: como en `offer`.
        let index = unsafe { (&raw const (*rings).used.index).read_volatile() };
        if index == self.returned {
            return None;
        }
        // Ni leer nada antes de saber que ha llegado.
        fence(Ordering::SeqCst);
        let slot = usize::from(self.returned) % LENGTH;
        self.returned = self.returned.wrapping_add(1);
        // SAFETY: como en `offer`.
        let (first, length) = unsafe { (&raw const (*rings).used.ring[slot]).read_volatile() };
        Some((first as usize, length as usize))
    }
}
