//! Enciende el núcleo dentro de `rv64-machine`, donde se puede mirar por dentro mientras corre.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;

use abi::{
    MAX_PROCESSES, MAX_SOCKETS, NetworkInfo, ProcessInfo, ProcessState, SocketInfo, SocketState,
};
use journaled_fs::{BLOCK_SIZE, FileSystem, Kind, Storage};
use rv64_core::mmu::{PAGE_SIZE, pte};
use rv64_core::{Disk, ElfImage, Event, Machine, Network, Stop};

const TARGET: &str = "riscv64imac-unknown-none-elf";
const RAM: usize = 128 << 20;

/// El disco de pruebas: 1 MiB.
const DISK_BLOCKS: usize = 256;
const PROGRAMS: [&str; 9] = [
    "cat", "count", "crash", "files", "ls", "network", "primes", "ps", "shell",
];
pub const NOTE: &str = "This is on the disk.\n";

/// Se compila aquí para no probar nunca un núcleo viejo.
static KERNEL: LazyLock<Result<Vec<u8>, String>> = LazyLock::new(|| {
    let directory = build("kernel", "release")?;
    read(&directory.join("kernel"))
});

static DISK: LazyLock<Result<Vec<u8>, String>> = LazyLock::new(|| {
    let directory = build("test-programs", "program")?;
    make_disk(&directory).map_err(|error| format!("disco: {error}"))
});

fn read(path: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|error| format!("{}: {error}", path.display()))
}

/// Compila para la máquina y devuelve la carpeta donde queda.
fn build(package: &str, profile: &str) -> Result<PathBuf, String> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let output = Command::new(env!("CARGO"))
        .args(["build", "--package", package, "--profile", profile])
        .args(["--target", TARGET, "--target-dir"])
        .arg(root.join("target"))
        .current_dir(&root)
        .output()
        .map_err(|error| format!("cargo: {error}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned());
    }
    Ok(root.join("target").join(TARGET).join(profile))
}

fn make_disk(programs: &Path) -> Result<Vec<u8>, String> {
    let mut image = vec![0; DISK_BLOCKS * BLOCK_SIZE];
    FileSystem::format(&mut image.as_mut_slice(), &mut Storage::new())
        .map_err(|error| error.to_string())?;
    edit_disk(&mut image, |disk| {
        for directory in ["/bin", "/home"] {
            disk.create(directory, Kind::Directory)?;
        }
        let note = disk.create("/home/note.txt", Kind::File)?;
        disk.write(note, 0, NOTE.as_bytes())
    })?;
    for name in PROGRAMS {
        let contents = read(&programs.join(name))?;
        edit_disk(&mut image, |disk| {
            let file = disk.create(&format!("/bin/{name}"), Kind::File)?;
            disk.write(file, 0, &contents)
        })?;
    }
    Ok(image)
}

/// Cambia un disco desde fuera.
pub fn edit_disk<T>(
    image: &mut [u8],
    change: impl FnOnce(&mut FileSystem<'_, &mut [u8]>) -> Result<T, journaled_fs::Error>,
) -> Result<T, String> {
    let mut storage = Storage::new();
    let mounted = FileSystem::mount(image, &mut storage);
    let (mut disk, _) = mounted.map_err(|error| error.to_string())?;
    change(&mut disk).map_err(|error| error.to_string())
}

pub fn disk_image() -> Result<Vec<u8>, String> {
    DISK.clone()
}

/// Una máquina recién encendida con el núcleo cargado y el disco de pruebas.
pub fn machine() -> Result<Machine, String> {
    machine_with(Some(disk_image()?))
}

pub fn machine_with(disk: Option<Vec<u8>>) -> Result<Machine, String> {
    let kernel = KERNEL.as_ref().map_err(Clone::clone)?;
    let image = ElfImage::parse(kernel).map_err(|error| error.to_string())?;
    let mut machine = Machine::new(RAM);
    machine.load(&image).map_err(|error| error.to_string())?;
    if let Some(disk) = disk {
        machine.bus.insert_disk(Disk::new(disk));
    }
    Ok(machine)
}

/// Dirección de un símbolo del núcleo.
pub fn symbol(name: &str) -> Result<u64, String> {
    let kernel = KERNEL.as_ref().map_err(Clone::clone)?;
    let image = ElfImage::parse(kernel).map_err(|error| error.to_string())?;
    image
        .symbol(name)
        .map_err(|error| error.to_string())?
        .ok_or(format!("no hay ningún símbolo {name}"))
}

/// Los procesos que hay, leídos de la lista que el núcleo deja en la memoria.
pub fn processes(machine: &Machine) -> Result<Vec<ProcessInfo>, String> {
    let list = machine
        .bus
        .ram(symbol("PROCESS_LIST")?, ProcessInfo::SIZE * MAX_PROCESSES)
        .ok_or("la lista de procesos está fuera de la RAM")?;
    let (slots, _) = list.as_chunks();
    let processes = slots.iter().map(ProcessInfo::from_bytes);
    Ok(processes
        .filter(|process| process.state != ProcessState::Free)
        .collect())
}

/// Quién es la máquina en la red y qué conexiones tiene, leído de lo que el núcleo deja en la memoria.
pub fn network(machine: &Machine) -> Result<(Option<NetworkInfo>, Vec<SocketInfo>), String> {
    let size = NetworkInfo::SIZE + SocketInfo::SIZE * MAX_SOCKETS;
    let published = machine.bus.ram(symbol("NETWORK")?, size);
    let (info, sockets) = published
        .and_then(|bytes| bytes.split_first_chunk())
        .ok_or("la red está fuera de la RAM")?;
    let (slots, _) = sockets.as_chunks();
    let sockets = slots.iter().map(SocketInfo::from_bytes);
    let sockets = sockets.filter(|socket| socket.state != SocketState::Free);
    Ok((NetworkInfo::from_bytes(info), sockets.collect()))
}

/// Varias máquinas en el mismo cable.
pub struct Lan {
    pub machines: Vec<Machine>,
    /// Lo que ha escrito cada una.
    pub outputs: Vec<String>,
    /// Las desenchufadas: siguen corriendo, pero ni oyen ni se las oye.
    pub unplugged: Vec<bool>,
}

impl Lan {
    pub fn new(count: u8) -> Result<Lan, String> {
        let machine = |number| {
            let mut machine = machine()?;
            let card = Network::new([2, 0, 0, 0, 0, number]);
            machine.bus.insert_network(card);
            Ok(machine)
        };
        let machines = (1..=count)
            .map(machine)
            .collect::<Result<Vec<_>, String>>()?;
        Ok(Lan {
            outputs: vec![String::new(); machines.len()],
            unplugged: vec![false; machines.len()],
            machines,
        })
    }

    pub fn type_in(&mut self, index: usize, keys: &str) {
        self.machines[index].bus.push_input(keys.as_bytes());
    }

    /// Un rato de todas a la vez. Falso si ya no va a pasar nada más.
    fn turn(&mut self) -> bool {
        const STEPS: u64 = 100_000;
        let mut is_busy = false;
        for index in 0..self.machines.len() {
            let machine = &mut self.machines[index];
            is_busy |= machine.run(STEPS) == Stop::Budget;
            self.outputs[index].push_str(&output(machine));
            let frames = machine.bus.take_frames();
            if self.unplugged[index] {
                continue;
            }
            for frame in frames {
                is_busy = true;
                for (other, machine) in self.machines.iter_mut().enumerate() {
                    if other != index && !self.unplugged[other] {
                        machine.bus.receive_frame(&frame);
                    }
                }
            }
        }
        // Con todas dormidas se salta a lo primero que despierte a una.
        let running = self.machines.iter_mut();
        let sleeping = running.filter(|machine| machine.power_off().is_none());
        is_busy
            || sleeping
                .filter(|machine| machine.ticks_until_timer().is_some())
                .min_by_key(|machine| machine.ticks_until_timer())
                .is_some_and(Machine::skip_to_timer)
    }

    /// Corre hasta que la máquina `index` haya escrito `text`, y devuelve lo que va detrás. Lo ya
    /// visto no se vuelve a mirar.
    pub fn wait_for(&mut self, index: usize, text: &str) -> Result<(), String> {
        let mut goes_on = true;
        for _ in 0..20_000 {
            if let Some(at) = self.outputs[index].find(text) {
                self.outputs[index].drain(..at + text.len());
                return Ok(());
            }
            if !goes_on {
                break;
            }
            goes_on = self.turn();
        }
        let seen = &self.outputs;
        Err(format!(
            "la máquina {index} no ha escrito {text:?}: {seen:#?}"
        ))
    }

    /// Lo mismo, hasta que se cumpla algo.
    pub fn wait_until(&mut self, mut condition: impl FnMut(&Lan) -> bool) -> bool {
        (0..20_000).any(|_| {
            self.turn();
            condition(self)
        })
    }
}

/// Corre hasta que la máquina se apaga o no queda nada que hacer sin que alguien teclee. Las
/// esperas se saltan. Devuelve lo que ha salido por la terminal.
pub fn run_until_idle(machine: &mut Machine, max_steps: u64) -> (String, Stop) {
    let limit = machine.steps() + max_steps;
    let stop = loop {
        match machine.run(limit - machine.steps()) {
            Stop::Waiting if machine.skip_to_timer() => {}
            stop => break stop,
        }
    };
    (output(machine), stop)
}

/// Lo que ha salido por la terminal desde la última vez.
pub fn output(machine: &mut Machine) -> String {
    String::from_utf8_lossy(&machine.bus.take_output()).replace("\r\n", "\n")
}

/// Una página, normal o grande, tal como está en las tablas.
#[derive(Clone, Copy, Debug)]
pub struct Page {
    pub address: u64,
    pub physical: u64,
    pub size: u64,
    pub flags: u64,
}

impl Page {
    pub fn allows(&self, flags: u64) -> bool {
        self.flags & flags == flags
    }

    pub fn contains(&self, address: u64) -> bool {
        (self.address..self.address + self.size).contains(&address)
    }
}

/// Todo lo que está mapeado ahora mismo, leído de las tablas que hay en la memoria.
pub fn pages(machine: &Machine) -> Vec<Page> {
    let mut found = Vec::new();
    if let Some(root) = machine.hart.csrs.page_table_root() {
        walk(machine, root * PAGE_SIZE, 0, PAGE_SIZE << 18, &mut found);
    }
    found
}

fn walk(machine: &Machine, table: u64, base: u64, size: u64, found: &mut Vec<Page>) {
    let Some(bytes) = machine.bus.ram(table, PAGE_SIZE as usize) else {
        panic!("la tabla {table:#x} está fuera de la RAM");
    };
    let (entries, _) = bytes.as_chunks::<8>();
    for (index, entry) in (0..).zip(entries) {
        let entry = u64::from_le_bytes(*entry);
        let address = base + index * size;
        let physical = (entry >> pte::PPN_SHIFT) * PAGE_SIZE;
        if entry & pte::VALID == 0 {
            continue;
        }
        if entry & (pte::READ | pte::WRITE | pte::EXECUTE) == 0 {
            walk(machine, physical, address, size >> 9, found);
        } else {
            found.push(Page {
                address,
                physical,
                size,
                flags: entry & 0xff,
            });
        }
    }
}

/// Avanza paso a paso hasta que se cumpla la condición. Devuelve si llegó a cumplirse.
pub fn run_until(
    machine: &mut Machine,
    max_steps: u64,
    mut condition: impl FnMut(&Machine, Event) -> bool,
) -> bool {
    (0..max_steps).any(|_| {
        let event = machine.step();
        condition(machine, event)
    })
}
