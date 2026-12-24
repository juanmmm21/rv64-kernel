//! El disco: un dispositivo de bloques virtio, en la primera ranura de la placa.
//!
//! Se espera a cada petición sin soltar el procesador (ADR 0004).

use core::{hint, ptr};

use journaled_fs::{BLOCK_SIZE, Block, BlockDevice, DeviceError};

use crate::layout;
use crate::virtio::{Buffer, Device, Queue, VirtioError};

const BLOCK_DEVICE: u32 = 2;
/// Sin poder vaciar la caché del disco, el diario no serviría de nada.
const FEATURE_FLUSH: u32 = 1 << 9;

const REQUEST_READ: u32 = 0;
const REQUEST_WRITE: u32 = 1;
const REQUEST_FLUSH: u32 = 4;
const RESULT_OK: u8 = 0;
const SECTORS_PER_BLOCK: u64 = (BLOCK_SIZE / 512) as u64;

/// Solo hay una petición a la vez, de tres trozos como mucho.
const QUEUE_LENGTH: usize = 4;

#[repr(C)]
struct Header {
    kind: u32,
    reserved: u32,
    sector: u64,
}

/// Lo que acompaña a los datos en cada petición.
#[repr(C)]
struct Envelope {
    header: Header,
    result: u8,
}

pub struct Disk {
    device: Device,
    queue: Queue<QUEUE_LENGTH>,
    blocks: u32,
}

impl Disk {
    pub fn new() -> Result<Disk, VirtioError> {
        let device = Device::find(layout::DISK, BLOCK_DEVICE, FEATURE_FLUSH)?;
        let queue = Queue::new(device, 0, false)?;
        device.start();
        let [low, high] = [0, 4].map(|offset| u64::from(device.configuration(offset)));
        let sectors = high << 32 | low;
        Ok(Disk {
            device,
            queue,
            // Lo que pase de 32 bits no lo puede usar nadie.
            blocks: u32::try_from(sectors / SECTORS_PER_BLOCK).unwrap_or(u32::MAX),
        })
    }

    /// Pide algo y espera. `data` es dónde empieza el bloque de datos y si lo escribe el disco.
    fn request(
        &mut self,
        kind: u32,
        block: u32,
        data: Option<(usize, bool)>,
    ) -> Result<(), DeviceError> {
        const PENDING: u8 = 0xff;
        let envelope: *mut Envelope = ptr::with_exposed_provenance_mut(self.queue.spare_room());
        let header = Header {
            kind,
            reserved: 0,
            sector: u64::from(block) * SECTORS_PER_BLOCK,
        };
        // SAFETY: esa memoria es de este disco y no hay otra petición en marcha. Va volátil porque
        // también la lee y la escribe el dispositivo.
        let (header, result) = unsafe {
            (&raw mut (*envelope).header).write_volatile(header);
            (&raw mut (*envelope).result).write_volatile(PENDING);
            (&raw const (*envelope).header, &raw const (*envelope).result)
        };
        let header = Buffer {
            address: header.addr(),
            length: size_of::<Header>(),
            is_incoming: false,
        };
        let last = Buffer {
            address: result.addr(),
            length: 1,
            is_incoming: true,
        };
        match data {
            Some((address, is_incoming)) => {
                let data = Buffer {
                    address,
                    length: BLOCK_SIZE,
                    is_incoming,
                };
                self.queue.offer(0, [header, data, last].into_iter());
            }
            None => self.queue.offer(0, [header, last].into_iter()),
        }
        while self.queue.take().is_none() {
            if self.device.is_broken() {
                return Err(DeviceError);
            }
            hint::spin_loop();
        }
        // SAFETY: como arriba, y el disco ya ha acabado.
        match unsafe { result.read_volatile() } {
            RESULT_OK => Ok(()),
            _ => Err(DeviceError),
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
