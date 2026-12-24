//! La red: una tarjeta virtio en la segunda ranura de la placa, la pila TCP/IP y de qué programa es
//! cada conexión.

use core::array;
use core::cell::UnsafeCell;
use core::ptr;
use core::sync::atomic::{AtomicBool, Ordering};

use abi::{CallError, Ipv4Address, MacAddress, NetworkInfo, SocketInfo, SocketState};
use tcpip::{Error, MAX_FRAME, MAX_SOCKETS, PingId, SocketId, Stack, State};

use crate::frames::{Frame, PAGE_SIZE};
use crate::virtio::{Buffer, Device, Queue, VirtioError};
use crate::{clock, layout};

const NETWORK_CARD: u32 = 1;
const FEATURE_MAC: u32 = 1 << 5;
const RECEIVE_QUEUE: u32 = 0;
const SEND_QUEUE: u32 = 1;
/// Va delante de cada trama. Solo dice algo si la tarjeta hace trabajo del núcleo, y no se le pide.
const HEADER: usize = 12;
/// La trama más larga y su cabecera caben en media página.
const BUFFER: usize = PAGE_SIZE / 2;
const BUFFERS: usize = 16;

const NETWORK_ADDRESS: Ipv4Address = Ipv4Address([10, 0, 0, 0]);
const TICKS_PER_MICROSECOND: usize = clock::TICKS_PER_MILLISECOND / 1000;

/// Las conexiones no caben en la pila del núcleo.
struct Workspace {
    stack: UnsafeCell<Stack>,
    taken: AtomicBool,
}

// SAFETY: solo `take_workspace` llega al contenido, y lo entrega una vez.
unsafe impl Sync for Workspace {}

static WORKSPACE: Workspace = Workspace {
    stack: UnsafeCell::new(Stack::new(NETWORK_ADDRESS)),
    taken: AtomicBool::new(false),
};

fn take_workspace() -> &'static mut Stack {
    assert!(
        !WORKSPACE.taken.swap(true, Ordering::Relaxed),
        "the network is already running"
    );
    // SAFETY: es la primera vez que se pide, así que no hay otra referencia.
    unsafe { &mut *WORKSPACE.stack.get() }
}

/// La dirección y las conexiones, en memoria y en un formato fijo para quien mire la máquina desde
/// fuera, como la lista de procesos.
#[repr(C)]
struct Published {
    network: [u8; NetworkInfo::SIZE],
    sockets: [[u8; SocketInfo::SIZE]; MAX_SOCKETS],
}

#[repr(transparent)]
struct Showcase(UnsafeCell<Published>);

// SAFETY: solo la toca `Network::publish`, y hay un hart sin interrupciones en el núcleo.
unsafe impl Sync for Showcase {}

// SAFETY: el nombre es para encontrarla desde fuera y no hay otro igual.
#[unsafe(no_mangle)]
static NETWORK: Showcase = Showcase(UnsafeCell::new(Published {
    network: [0; NetworkInfo::SIZE],
    sockets: [[0; SocketInfo::SIZE]; MAX_SOCKETS],
}));

/// Los sitios para tramas de una cola. No se devuelven nunca: la tarjeta los usa hasta que se apaga
/// la máquina.
struct Buffers([usize; BUFFERS / 2]);

impl Buffers {
    fn new() -> Result<Buffers, VirtioError> {
        let mut pages = [0; BUFFERS / 2];
        for page in &mut pages {
            *page = Frame::allocate()?.into_address();
        }
        Ok(Buffers(pages))
    }

    fn address(&self, index: usize) -> usize {
        self.0[index / 2] + index % 2 * BUFFER
    }

    /// # Safety
    /// No puede tenerlo la tarjeta.
    unsafe fn contents(&mut self, index: usize) -> &mut [u8; BUFFER] {
        // SAFETY: la página es de esta lista, que está prestada en exclusiva, y ahora no la usa
        // nadie más, según quien llama.
        unsafe { &mut *ptr::with_exposed_provenance_mut(self.address(index)) }
    }
}

struct Receiver {
    queue: Queue<BUFFERS>,
    buffers: Buffers,
}

impl Receiver {
    fn new(device: Device) -> Result<Receiver, VirtioError> {
        Ok(Receiver {
            queue: Queue::new(device, RECEIVE_QUEUE, true)?,
            buffers: Buffers::new()?,
        })
    }

    fn offer(&mut self, index: usize) {
        let buffer = Buffer {
            address: self.buffers.address(index),
            length: BUFFER,
            is_incoming: true,
        };
        self.queue.offer(index, [buffer].into_iter());
    }

    /// Enseña a `action` la siguiente trama que haya llegado. Falso si no hay ninguna.
    fn next(&mut self, action: impl FnOnce(&[u8])) -> bool {
        let Some((index, length)) = self.queue.take() else {
            return false;
        };
        // SAFETY: la tarjeta acaba de devolverlo, y no lo recupera hasta `offer`.
        let contents = unsafe { self.buffers.contents(index) };
        if let Some(frame) = contents.get(HEADER..length) {
            action(frame);
        }
        self.offer(index);
        true
    }
}

struct Sender {
    queue: Queue<BUFFERS>,
    buffers: Buffers,
    /// Los que tiene la tarjeta.
    is_busy: [bool; BUFFERS],
}

impl Sender {
    fn new(device: Device) -> Result<Sender, VirtioError> {
        Ok(Sender {
            queue: Queue::new(device, SEND_QUEUE, false)?,
            buffers: Buffers::new()?,
            is_busy: [false; BUFFERS],
        })
    }

    fn send(&mut self, frame: &[u8]) {
        const { assert!(HEADER + MAX_FRAME <= BUFFER) };
        while let Some((index, _)) = self.queue.take() {
            self.is_busy[index] = false;
        }
        // Si la tarjeta no da abasto la trama se pierde, como en cualquier red.
        let Some(index) = self.is_busy.iter().position(|is_busy| !is_busy) else {
            return;
        };
        self.is_busy[index] = true;
        // SAFETY: se acaba de ver que no lo tiene la tarjeta.
        let contents = unsafe { self.buffers.contents(index) };
        contents[..HEADER].fill(0);
        contents[HEADER..HEADER + frame.len()].copy_from_slice(frame);
        let buffer = Buffer {
            address: self.buffers.address(index),
            length: HEADER + frame.len(),
            is_incoming: false,
        };
        self.queue.offer(index, [buffer].into_iter());
    }
}

/// Algo de la red a lo que puede esperar un programa.
#[derive(Clone, Copy, Debug)]
pub enum NetworkEvent {
    /// Que haya dirección.
    Address,
    /// Que una conexión se haga, o no se pueda.
    Connected(SocketId),
    Readable(SocketId),
    Writable(SocketId),
    Answered(PingId),
}

pub struct Network {
    device: Device,
    receiver: Receiver,
    sender: Sender,
    pub stack: &'static mut Stack,
    /// Qué programa tiene cada conexión.
    owners: [Option<(SocketId, usize)>; MAX_SOCKETS],
}

impl Network {
    /// Solo puede llamarse una vez. `None` si no hay tarjeta: el resto funciona igual.
    pub fn new() -> Result<Option<Network>, VirtioError> {
        let device = match Device::find(layout::NETWORK, NETWORK_CARD, FEATURE_MAC) {
            Ok(device) => device,
            Err(VirtioError::Missing) => return Ok(None),
            Err(error) => return Err(error),
        };
        let mut receiver = Receiver::new(device)?;
        let sender = Sender::new(device)?;
        device.start();
        for index in 0..BUFFERS {
            receiver.offer(index);
        }
        let [a, b, c, d] = device.configuration(0).to_le_bytes();
        let [e, f, ..] = device.configuration(4).to_le_bytes();
        let mac = MacAddress([a, b, c, d, e, f]);
        let stack = take_workspace();
        stack.start(
            mac,
            u64::from_be_bytes([0, 0, a, b, c, d, e, f]) ^ (clock::now() as u64) << 16,
        );
        let network = Network {
            device,
            receiver,
            sender,
            stack,
            owners: [None; MAX_SOCKETS],
        };
        network.publish();
        Ok(Some(network))
    }

    /// Atiende lo que haya llegado y lo que toque a esta hora.
    pub fn poll(&mut self) {
        self.device.acknowledge();
        let now = now();
        let mut is_due = self.stack.next_deadline().is_some_and(|at| at <= now);
        let (stack, sender) = (&mut *self.stack, &mut self.sender);
        while self.receiver.next(|frame| {
            stack.receive(frame, now, &mut |frame| sender.send(frame));
        }) {
            is_due = true;
        }
        if is_due {
            self.flush();
        }
    }

    /// Manda lo que haya pendiente. Hay que llamarla después de cada cambio en `stack`.
    pub fn flush(&mut self) {
        let sender = &mut self.sender;
        self.stack.poll(now(), &mut |frame| sender.send(frame));
        self.publish();
    }

    /// Cuándo hay que volver a llamar a `poll` aunque no llegue nada, en la hora del reloj.
    pub fn deadline(&self) -> Option<usize> {
        let deadline = self.stack.next_deadline()?;
        Some((deadline as usize).saturating_mul(TICKS_PER_MICROSECOND))
    }

    pub fn has_happened(&self, event: NetworkEvent) -> bool {
        match event {
            NetworkEvent::Address => self.stack.address().is_some(),
            NetworkEvent::Connected(socket) => {
                self.stack.is_connected(socket) != Err(Error::WouldBlock)
            }
            NetworkEvent::Readable(socket) => self.stack.is_readable(socket),
            NetworkEvent::Writable(socket) => self.stack.is_writable(socket),
            NetworkEvent::Answered(ping) => self.stack.is_ping_done(ping),
        }
    }

    /// Apunta que una conexión es de ese programa.
    pub fn give(&mut self, socket: SocketId, process: usize) {
        if let Some(place) = self.owners.iter_mut().find(|owner| owner.is_none()) {
            *place = Some((socket, process));
        }
    }

    /// La conexión que un programa llama `number`, si es suya.
    pub fn socket(&self, number: usize, process: usize) -> Result<SocketId, CallError> {
        let bits = u32::try_from(number).map_err(|_| CallError::NO_SUCH_SOCKET)?;
        let socket = SocketId::from_bits(bits);
        if self.owners.contains(&Some((socket, process))) {
            Ok(socket)
        } else {
            Err(CallError::NO_SUCH_SOCKET)
        }
    }

    pub fn close(&mut self, socket: SocketId) -> Result<(), Error> {
        for owner in &mut self.owners {
            if owner.is_some_and(|(owned, _)| owned == socket) {
                *owner = None;
            }
        }
        self.stack.close(socket)
    }

    /// Suelta todo lo de un programa que termina.
    pub fn release(&mut self, process: usize) {
        for index in 0..self.owners.len() {
            if let Some((socket, owner)) = self.owners[index]
                && owner == process
            {
                self.owners[index] = None;
                // Solo puede fallar si ya no existe.
                let _ = self.stack.close(socket);
            }
        }
        self.flush();
    }

    pub fn info(&self) -> NetworkInfo {
        NetworkInfo {
            mac: self.stack.mac(),
            address: self.stack.address(),
        }
    }

    pub fn socket_info(&self, position: usize) -> Option<SocketInfo> {
        let socket = self.stack.sockets().nth(position)?;
        let owner = self.owners.iter().flatten();
        let mut owner = owner.filter(|(owned, _)| *owned == socket.id);
        let (address, port) = socket.remote.unzip();
        Some(SocketInfo {
            socket: u64::from(socket.id.to_bits()),
            process: owner.next().map_or(0, |(_, process)| *process as u64),
            state: match socket.state {
                None => SocketState::Listening,
                Some(State::SynSent | State::SynReceived) => SocketState::Connecting,
                Some(State::Established) => SocketState::Connected,
                Some(State::Closed) => SocketState::Closed,
                Some(_) => SocketState::Closing,
            },
            local_port: socket.local_port,
            remote_address: address,
            remote_port: port.unwrap_or(0),
        })
    }

    fn publish(&self) {
        let sockets = array::from_fn(|position| {
            self.socket_info(position)
                .map_or([0; SocketInfo::SIZE], |info| info.to_bytes())
        });
        let published = Published {
            network: self.info().to_bytes(),
            sockets,
        };
        // SAFETY: nadie más tiene una referencia. Volátil porque el núcleo no la lee y el compilador
        // podría ahorrársela.
        unsafe { NETWORK.0.get().write_volatile(published) };
    }
}

fn now() -> u64 {
    (clock::now() / TICKS_PER_MICROSECOND) as u64
}

/// Lo que se le dice a un programa de un error de la red.
pub fn call_error(error: Error) -> CallError {
    match error {
        Error::NoSuchSocket => CallError::NO_SUCH_SOCKET,
        Error::Refused => CallError::REFUSED,
        Error::TimedOut => CallError::TIMED_OUT,
        Error::PortInUse => CallError::PORT_IN_USE,
        Error::TooManySockets => CallError::TOO_MANY_SOCKETS,
        Error::Unreachable => CallError::UNREACHABLE,
        // Los dos primeros se esperan en vez de contarse.
        Error::WouldBlock | Error::NoAddress | Error::Finished | Error::Lost => {
            CallError::CONNECTION_LOST
        }
    }
}
