//! Quién corre y quién espera.
//!
//! Los programas se turnan: cada uno corre hasta que se le acaba el tiempo o tiene que esperar
//! algo. Uno que espera deja apuntado el qué, y su llamada se repite cuando ya puede cumplirse.

use core::array;
use core::cell::UnsafeCell;
use core::fmt;

use abi::{CallError, KILLED, MAX_PROCESSES, Name, ProcessInfo, ProcessState};

use crate::console::println;
use crate::csr;
use crate::elf::ElfError;
use crate::files::{self, Files};
use crate::keyboard::Keyboard;
use crate::network::{Network, NetworkEvent};
use crate::paging::{KernelSpace, MapError};
use crate::process::{Launch, LoadError, Process, Wait};
use crate::syscall::{self, Outcome};
use crate::trap::Trap;
use crate::{clock, console, plic};

const TIME_SLICE_MILLISECONDS: usize = 10;
/// El primer programa. La máquina se apaga con él.
const FIRST: usize = 1;

/// La lista de procesos, en memoria y en un formato fijo para quien mire la máquina desde fuera.
/// El núcleo la escribe y no la lee nunca.
#[repr(transparent)]
struct ProcessList(UnsafeCell<[[u8; ProcessInfo::SIZE]; MAX_PROCESSES]>);

// SAFETY: solo la toca `Scheduler::publish`, y hay un hart sin interrupciones en el núcleo.
unsafe impl Sync for ProcessList {}

// SAFETY: el nombre es para encontrarla desde fuera y no hay otro igual.
#[unsafe(no_mangle)]
static PROCESS_LIST: ProcessList =
    ProcessList(UnsafeCell::new([[0; ProcessInfo::SIZE]; MAX_PROCESSES]));

#[expect(
    clippy::large_enum_variant,
    reason = "no hay memoria dinámica donde llevarse el proceso, y son pocos huecos"
)]
enum Slot {
    Free,
    Alive(Process),
    /// Ya no tiene memoria: solo queda lo que su padre puede preguntar.
    Finished {
        id: usize,
        parent: usize,
        name: Name,
        code: usize,
    },
}

#[derive(Clone, Copy, Debug)]
pub enum SpawnError {
    Refused(CallError),
    Load(LoadError),
}

impl From<CallError> for SpawnError {
    fn from(error: CallError) -> SpawnError {
        SpawnError::Refused(error)
    }
}

impl From<LoadError> for SpawnError {
    fn from(error: LoadError) -> SpawnError {
        SpawnError::Load(error)
    }
}

/// Al programa que pidió arrancarlo le basta con menos detalle.
impl From<SpawnError> for CallError {
    fn from(error: SpawnError) -> CallError {
        match error {
            SpawnError::Refused(error) => error,
            SpawnError::Load(LoadError::Memory(MapError::OutOfMemory)) => CallError::OUT_OF_MEMORY,
            SpawnError::Load(LoadError::File(ElfError::Disk(error))) => files::call_error(error),
            SpawnError::Load(_) => CallError::NOT_EXECUTABLE,
        }
    }
}

impl fmt::Display for SpawnError {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match self {
            SpawnError::Refused(error) => error.fmt(formatter),
            SpawnError::Load(error) => error.fmt(formatter),
        }
    }
}

pub struct Scheduler {
    space: KernelSpace,
    pub files: Files,
    pub keyboard: Keyboard,
    network: Option<Network>,
    slots: [Slot; MAX_PROCESSES],
    last: usize,
    next_id: usize,
    /// Cómo ha terminado el primer programa.
    exit_code: Option<usize>,
}

impl Scheduler {
    pub fn new(space: KernelSpace, files: Files, network: Option<Network>) -> Scheduler {
        let keyboard = Keyboard::new();
        plic::init();
        Scheduler {
            space,
            files,
            keyboard,
            network,
            slots: array::from_fn(|_| Slot::Free),
            last: 0,
            next_id: FIRST,
            exit_code: None,
        }
    }

    /// Reparte el procesador hasta que termina el primer programa. Devuelve su código, y los
    /// ficheros para cerrarlos.
    pub fn run(mut self) -> (usize, Files) {
        loop {
            self.poll_devices();
            if let Some(code) = self.exit_code {
                return (code, self.files);
            }
            match self.next() {
                Some(index) => self.turn(index),
                None => self.idle(),
            }
        }
    }

    /// Lo deja todo sin haber llegado a correr nada.
    pub fn stop(self) -> Files {
        self.files
    }

    /// Arranca un programa y devuelve su número. Sin padre, nadie le espera.
    pub fn spawn(&mut self, launch: &Launch) -> Result<usize, SpawnError> {
        let slot = self
            .slots
            .iter()
            .position(|slot| matches!(slot, Slot::Free))
            .ok_or(CallError::TOO_MANY_PROCESSES)?;
        let id = self.next_id;
        let process = Process::load(id, launch, &mut self.files, &self.space)?;
        self.next_id += 1;
        self.slots[slot] = Slot::Alive(process);
        self.publish(slot, false);
        Ok(id)
    }

    /// Cómo ha terminado un hijo de `parent`, o `None` si sigue en marcha. Solo se puede
    /// preguntar una vez.
    pub fn collect(&mut self, parent: usize, child: usize) -> Result<Option<usize>, CallError> {
        for index in 0..MAX_PROCESSES {
            match &self.slots[index] {
                Slot::Alive(process) if process.id == child && process.parent == Some(parent) => {
                    return Ok(None);
                }
                Slot::Finished {
                    id,
                    parent: of,
                    code,
                    ..
                } if *id == child && *of == parent => {
                    let code = *code;
                    self.release(index);
                    return Ok(Some(code));
                }
                _ => {}
            }
        }
        Err(CallError::NO_SUCH_PROCESS)
    }

    pub fn kill(&mut self, id: usize) -> Result<(), CallError> {
        if id == FIRST {
            return Err(CallError::NOT_ALLOWED);
        }
        let index = self.find(id).ok_or(CallError::NO_SUCH_PROCESS)?;
        self.finish(index, KILLED);
        Ok(())
    }

    pub fn info(&self, index: usize) -> Option<ProcessInfo> {
        Some(match self.slots.get(index)? {
            Slot::Free => ProcessInfo::default(),
            Slot::Alive(process) => process.info(),
            Slot::Finished {
                id, parent, name, ..
            } => ProcessInfo {
                name: *name,
                id: *id as u64,
                parent: *parent as u64,
                state: ProcessState::Finished,
                ..ProcessInfo::default()
            },
        })
    }

    pub fn process_mut(&mut self, index: usize) -> Option<&mut Process> {
        match self.slots.get_mut(index) {
            Some(Slot::Alive(process)) => Some(process),
            _ => None,
        }
    }

    /// Un programa y los ficheros, para trabajar con los dos a la vez.
    pub fn process_and_files(&mut self, index: usize) -> Option<(&mut Process, &mut Files)> {
        match self.slots.get_mut(index) {
            Some(Slot::Alive(process)) => Some((process, &mut self.files)),
            _ => None,
        }
    }

    /// Un programa y la red, si hay tarjeta.
    pub fn process_and_network(&mut self, index: usize) -> Option<(&mut Process, &mut Network)> {
        match (self.slots.get_mut(index), &mut self.network) {
            (Some(Slot::Alive(process)), Some(network)) => Some((process, network)),
            _ => None,
        }
    }

    fn find(&self, id: usize) -> Option<usize> {
        self.slots
            .iter()
            .position(|slot| matches!(slot, Slot::Alive(process) if process.id == id))
    }

    /// El siguiente que puede correr, empezando por el de detrás del último.
    fn next(&self) -> Option<usize> {
        let now = clock::now();
        (1..=MAX_PROCESSES)
            .map(|step| (self.last + step) % MAX_PROCESSES)
            .find(|index| self.can_run(*index, now))
    }

    fn can_run(&self, index: usize, now: usize) -> bool {
        let Slot::Alive(process) = &self.slots[index] else {
            return false;
        };
        match process.wait {
            None => true,
            Some(Wait::Until(time)) => time <= now,
            Some(Wait::Keyboard(until)) => {
                !self.keyboard.is_empty() || until.is_some_and(|time| time <= now)
            }
            Some(Wait::Child(child)) => self.find(child).is_none(),
            Some(Wait::Network(event)) => self.has_happened(event),
            Some(Wait::Input(socket, until)) => {
                !self.keyboard.is_empty()
                    || self.has_happened(NetworkEvent::Readable(socket))
                    || until.is_some_and(|time| time <= now)
            }
        }
    }

    fn has_happened(&self, event: NetworkEvent) -> bool {
        let network = self.network.as_ref();
        network.is_some_and(|network| network.has_happened(event))
    }

    /// Da el procesador a un programa hasta que se le acaba el tiempo o tiene que esperar.
    fn turn(&mut self, index: usize) {
        self.last = index;
        clock::set_alarm(clock::after(TIME_SLICE_MILLISECONDS));
        let Slot::Alive(process) = &mut self.slots[index] else {
            return;
        };
        match process.wait.take() {
            None | Some(Wait::Until(_)) => {}
            waited @ Some(
                Wait::Keyboard(_) | Wait::Child(_) | Wait::Network(_) | Wait::Input(..),
            ) => self.serve(index, waited),
        }
        loop {
            self.publish(index, true);
            let Slot::Alive(process) = &mut self.slots[index] else {
                return;
            };
            if process.wait.is_some() {
                break;
            }
            match process.run(&self.space) {
                Trap::SystemCall => self.serve(index, None),
                Trap::Interrupt => break,
                Trap::Fault { reason, value } => {
                    let pc = process.context.pc;
                    let name = process.name;
                    let name = name.as_str();
                    println!("{name}: killed: {reason} at {pc:#x}, value {value:#x}");
                    self.finish(index, KILLED);
                }
            }
        }
        self.publish(index, false);
    }

    /// Atiende la llamada que tiene a medias un programa. Si ya se intentó, `waited` es lo que ha
    /// estado esperando.
    fn serve(&mut self, index: usize, waited: Option<Wait>) {
        let outcome = syscall::handle(self, index, waited);
        // Puede haberse matado a sí mismo.
        let Some(process) = self.process_mut(index) else {
            return;
        };
        match outcome {
            Outcome::Return(result) => process.context.finish_call(abi::encode(result)),
            Outcome::Sleep(until) => {
                process.context.finish_call(0);
                process.wait = Some(Wait::Until(until));
            }
            Outcome::Retry(wait) => process.wait = Some(wait),
            Outcome::Exit(code) => self.finish(index, code),
        }
    }

    /// Termina un programa y recupera su memoria.
    fn finish(&mut self, index: usize, code: usize) {
        let Slot::Alive(process) = &self.slots[index] else {
            return;
        };
        let id = process.id;
        if let Some(network) = &mut self.network {
            if let Some(Wait::Network(NetworkEvent::Answered(ping))) = process.wait {
                network.stack.cancel_ping(ping);
            }
            network.release(id);
        }
        let rest = match process.parent {
            Some(parent) => Slot::Finished {
                id,
                parent,
                name: process.name,
                code,
            },
            None => Slot::Free,
        };
        self.slots[index] = rest;
        self.publish(index, false);
        if id == FIRST {
            self.exit_code = Some(code);
        }
        // Sus hijos se quedan sin nadie que les pregunte.
        for child in 0..MAX_PROCESSES {
            match &mut self.slots[child] {
                Slot::Alive(process) if process.parent == Some(id) => process.parent = None,
                Slot::Finished { parent, .. } if *parent == id => self.release(child),
                _ => {}
            }
        }
    }

    fn release(&mut self, index: usize) {
        self.slots[index] = Slot::Free;
        self.publish(index, false);
    }

    fn poll_devices(&mut self) {
        let source = plic::claim();
        self.poll_keyboard();
        if let Some(network) = &mut self.network {
            network.poll();
        }
        // Cuando ya nadie tiene por qué avisar: si no, volvería a saltar enseguida.
        if let Some(source) = source {
            plic::complete(source);
        }
    }

    fn poll_keyboard(&mut self) {
        let mut interrupted = None;
        let foreground = self.foreground();
        self.keyboard.poll(|| {
            interrupted = foreground;
            interrupted.is_some()
        });
        if let Some(index) = interrupted {
            console::write(b"^C\n");
            self.finish(index, KILLED);
        }
    }

    /// El programa al que termina Ctrl+C: el que espera el primero, o el que espera ese. Ninguno
    /// si lo quiere para él.
    fn foreground(&self) -> Option<usize> {
        let mut found = None;
        let mut index = self.find(FIRST)?;
        // Un hijo es siempre más nuevo que su padre, así que la cadena se acaba.
        while let Slot::Alive(Process {
            wait: Some(Wait::Child(child)),
            ..
        }) = &self.slots[index]
        {
            let Some(next) = self.find(*child) else { break };
            index = next;
            found = Some(index);
        }
        found.filter(
            |index| matches!(&self.slots[*index], Slot::Alive(process) if !process.keeps_control_c),
        )
    }

    /// Duerme el procesador hasta que haya que despertar a alguien o avise un dispositivo.
    fn idle(&self) {
        let wakes =
            self.slots.iter().filter_map(|slot| match slot {
                Slot::Alive(Process {
                    wait:
                        Some(
                            Wait::Until(time)
                            | Wait::Keyboard(Some(time))
                            | Wait::Input(_, Some(time)),
                        ),
                    ..
                }) => Some(*time),
                _ => None,
            });
        let network = self.network.as_ref().and_then(Network::deadline);
        clock::set_alarm(wakes.chain(network).min().unwrap_or(usize::MAX));
        // Despierta con las interrupciones apagadas: sigue por aquí, sin pasar por ningún trap.
        csr::wait_for_interrupt();
    }

    fn publish(&self, index: usize, running: bool) {
        let mut info = self.info(index).unwrap_or_default();
        if running && info.state == ProcessState::Ready {
            info.state = ProcessState::Running;
        }
        // SAFETY: nadie más tiene una referencia a la lista. Volátil porque el núcleo no la lee y
        // el compilador podría ahorrársela.
        unsafe {
            PROCESS_LIST
                .0
                .get()
                .cast::<[u8; ProcessInfo::SIZE]>()
                .add(index)
                .write_volatile(info.to_bytes());
        }
    }
}
