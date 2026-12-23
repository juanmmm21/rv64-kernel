//! El disco: un dispositivo de bloques virtio por MMIO, en la primera ranura de la placa.
//!
//! Se espera a cada petición sin soltar el procesador (ADR 0004).

use core::fmt;
use core::hint;
use core::ptr;
use core::sync::atomic::{Ordering, fence};

use journaled_fs::{BLOCK_SIZE, Block, BlockDevice, DeviceError};

use crate::frames::{Frame, OutOfMemory};
use crate::layout;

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
const STATUS: usize = 0x070;
const DESCRIPTORS_ADDRESS: usize = 0x080;
const AVAILABLE_ADDRESS: usize = 0x090;
const USED_ADDRESS: usize = 0x0a0;
const CAPACITY: usize = 0x100;

const MAGIC: u32 = u32::from_le_bytes(*b"virt");
const BLOCK_DEVICE: u32 = 2;
/// Bit 32, así que es el primero de la segunda mitad.
const FEATURE_VERSION_1: u32 = 1;
const FEATURE_FLUSH: u32 = 1 << 9;

const STATUS_ACKNOWLEDGE: u32 = 1;
const STATUS_DRIVER: u32 = 2;
const STATUS_DRIVER_OK: u32 = 4;
const STATUS_FEATURES_OK: u32 = 8;
const STATUS_NEEDS_RESET: u32 = 64;

const REQUEST_READ: u32 = 0;
const REQUEST_WRITE: u32 = 1;
const REQUEST_FLUSH: u32 = 4;
const RESULT_OK: u8 = 0;
const SECTORS_PER_BLOCK: u64 = (BLOCK_SIZE / 512) as u64;

/// Solo hay una petición a la vez, de tres trozos como mucho.
const QUEUE_LENGTH: usize = 4;
const DESCRIPTOR_NEXT: u16 = 1;
const DESCRIPTOR_WRITE: u16 = 2;
const NO_INTERRUPT: u16 = 1;

#[repr(C)]
struct Descriptor {
    address: u64,
    length: u32,
    flags: u16,
    next: u16,
}

#[repr(C)]
struct Available {
    flags: u16,
    index: u16,
    ring: [u16; QUEUE_LENGTH],
}

#[repr(C, align(4))]
struct Used {
    flags: u16,
    index: u16,
    ring: [(u32, u32); QUEUE_LENGTH],
}

#[repr(C)]
struct Header {
    kind: u32,
    reserved: u32,
    sector: u64,
}

/// Lo que se comparte con el disco. Cabe en una página.
#[repr(C, align(16))]
struct Shared {
    descriptors: [Descriptor; QUEUE_LENGTH],
    available: Available,
    used: Used,
    header: Header,
    result: u8,
}

#[derive(Clone, Copy, Debug)]
pub enum DiskError {
    Missing,
    Unsupported,
    OutOfMemory,
}

impl From<OutOfMemory> for DiskError {
    fn from(_: OutOfMemory) -> DiskError {
        DiskError::OutOfMemory
    }
}

impl fmt::Display for DiskError {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(match self {
            DiskError::Missing => "there is no disk",
            DiskError::Unsupported => "the disk is not of a known kind",
            DiskError::OutOfMemory => "out of memory",
        })
    }
}

pub struct Disk {
    shared: Frame,
    blocks: u32,
    sent: u16,
}

impl Disk {
    pub fn new() -> Result<Disk, DiskError> {
        if read(MAGIC_VALUE) != MAGIC || read(DEVICE_ID) != BLOCK_DEVICE {
            return Err(DiskError::Missing);
        }
        if read(VERSION) != 2 {
            return Err(DiskError::Unsupported);
        }
        let mut status = 0;
        let mut advance = |bit| {
            status |= bit;
            write(STATUS, status);
        };
        advance(0);
        advance(STATUS_ACKNOWLEDGE);
        advance(STATUS_DRIVER);
        // Sin poder vaciar la caché del disco, el diario no serviría de nada.
        for (half, wanted) in [(0, FEATURE_FLUSH), (1, FEATURE_VERSION_1)] {
            write(DEVICE_FEATURES_SELECT, half);
            if read(DEVICE_FEATURES) & wanted == 0 {
                return Err(DiskError::Unsupported);
            }
            write(DRIVER_FEATURES_SELECT, half);
            write(DRIVER_FEATURES, wanted);
        }
        advance(STATUS_FEATURES_OK);
        write(QUEUE_SELECT, 0);
        if read(STATUS) & STATUS_FEATURES_OK == 0 || read(QUEUE_SIZE_MAX) < QUEUE_LENGTH as u32 {
            return Err(DiskError::Unsupported);
        }

        let shared = Frame::allocate()?;
        let disk = Disk {
            shared,
            // Lo que pase de 32 bits no lo puede usar nadie.
            blocks: u32::try_from(capacity() / SECTORS_PER_BLOCK).unwrap_or(u32::MAX),
            sent: 0,
        };
        let queue = disk.shared();
        write(QUEUE_SIZE, QUEUE_LENGTH as u32);
        // SAFETY: solo se calculan direcciones dentro de la página compartida.
        let addresses = unsafe {
            [
                (
                    DESCRIPTORS_ADDRESS,
                    (&raw const (*queue).descriptors).addr(),
                ),
                (AVAILABLE_ADDRESS, (&raw const (*queue).available).addr()),
                (USED_ADDRESS, (&raw const (*queue).used).addr()),
            ]
        };
        for (register, address) in addresses {
            write(register, address as u32);
            write(register + 4, (address >> 32) as u32);
        }
        // SAFETY: la página es de este disco, que aún no la está usando.
        unsafe { (&raw mut (*queue).available.flags).write_volatile(NO_INTERRUPT) };
        write(QUEUE_READY, 1);
        advance(STATUS_DRIVER_OK);
        Ok(disk)
    }

    fn shared(&self) -> *mut Shared {
        ptr::with_exposed_provenance_mut(self.shared.address())
    }

    /// Pide algo y espera. `data` es dónde empieza el bloque de datos y si lo escribe el disco.
    fn request(
        &mut self,
        kind: u32,
        block: u32,
        data: Option<(usize, bool)>,
    ) -> Result<(), DeviceError> {
        const PENDING: u8 = 0xff;
        let shared = self.shared();
        let sent = self.sent;
        self.sent = sent.wrapping_add(1);
        // SAFETY: la página compartida es de este disco y está viva, y no hay otra petición en
        // marcha. Va todo volátil porque también la lee y la escribe el dispositivo.
        unsafe {
            let header = Header {
                kind,
                reserved: 0,
                sector: u64::from(block) * SECTORS_PER_BLOCK,
            };
            (&raw mut (*shared).header).write_volatile(header);
            (&raw mut (*shared).result).write_volatile(PENDING);
            let pieces = [
                Some((
                    (&raw const (*shared).header).addr(),
                    size_of::<Header>(),
                    false,
                )),
                data.map(|(address, incoming)| (address, BLOCK_SIZE, incoming)),
                Some(((&raw const (*shared).result).addr(), 1, true)),
            ];
            let count = pieces.iter().flatten().count();
            for (index, (address, length, incoming)) in pieces.into_iter().flatten().enumerate() {
                let more = index + 1 < count;
                let descriptor = Descriptor {
                    address: address as u64,
                    length: length as u32,
                    flags: if incoming { DESCRIPTOR_WRITE } else { 0 }
                        | if more { DESCRIPTOR_NEXT } else { 0 },
                    next: index as u16 + 1,
                };
                (&raw mut (*shared).descriptors[index]).write_volatile(descriptor);
            }
            let slot = usize::from(sent) % QUEUE_LENGTH;
            (&raw mut (*shared).available.ring[slot]).write_volatile(0);
            // El disco no puede ver el aviso antes que la petición.
            fence(Ordering::SeqCst);
            (&raw mut (*shared).available.index).write_volatile(self.sent);
            fence(Ordering::SeqCst);
            write(QUEUE_NOTIFY, 0);
            while (&raw const (*shared).used.index).read_volatile() != self.sent {
                if read(STATUS) & STATUS_NEEDS_RESET != 0 {
                    return Err(DeviceError);
                }
                hint::spin_loop();
            }
            // Ni leer los datos antes de saber que han llegado.
            fence(Ordering::SeqCst);
            match (&raw const (*shared).result).read_volatile() {
                RESULT_OK => Ok(()),
                _ => Err(DeviceError),
            }
        }
    }
}

impl BlockDevice for Disk {
    fn blocks(&self) -> u32 {
        self.blocks
    }

    fn read(&mut self, block: u32, contents: &mut Block) -> Result<(), DeviceError> {
        let address = contents.as_mut_ptr().expose_provenance();
        self.request(REQUEST_READ, block, Some((address, true)))
    }

    fn write(&mut self, block: u32, contents: &Block) -> Result<(), DeviceError> {
        let address = contents.as_ptr().expose_provenance();
        self.request(REQUEST_WRITE, block, Some((address, false)))
    }

    fn flush(&mut self) -> Result<(), DeviceError> {
        self.request(REQUEST_FLUSH, 0, None)
    }
}

/// En sectores.
fn capacity() -> u64 {
    u64::from(read(CAPACITY)) | u64::from(read(CAPACITY + 4)) << 32
}

fn register(offset: usize) -> *mut u32 {
    ptr::with_exposed_provenance_mut(layout::DISK + offset)
}

fn read(offset: usize) -> u32 {
    // SAFETY: la ranura existe en las dos máquinas, aunque no haya disco en ella.
    unsafe { register(offset).read_volatile() }
}

fn write(offset: usize, value: u32) {
    // SAFETY: como en `read`.
    unsafe { register(offset).write_volatile(value) }
}
