//! El núcleo de Vitrine. Arranca igual en `rv64-machine` y en la placa `virt` de QEMU.

#![no_std]
#![no_main]

mod boot;
mod clock;
mod console;
mod csr;
mod disk;
mod elf;
mod files;
mod frames;
mod global;
mod keyboard;
mod layout;
mod network;
mod paging;
mod path;
mod plic;
mod power;
mod process;
mod scheduler;
mod syscall;
mod trap;
mod uart;
mod virtio;

use core::panic::PanicInfo;

use abi::Name;
use console::println;
use journaled_fs::Recovery;
use network::Network;
use paging::KernelSpace;
use path::Path;
use process::Launch;
use scheduler::{Scheduler, SpawnError};

/// El programa con el que se habla. Si termina, se apaga la máquina.
const SHELL: &str = "/bin/shell";
/// Donde empieza, si existe.
const HOME: &str = "/home";

/// Primer código en modo supervisor.
extern "C" fn kernel_main() -> ! {
    trap::init();
    uart::init();
    frames::init();
    println!("Vitrine");
    let kernel = match KernelSpace::new() {
        Ok(kernel) => kernel,
        Err(error) => panic!("cannot map the kernel: {error}"),
    };
    kernel.activate();
    let free = frames::free_bytes();
    println!(
        "memory: {} KiB kernel, {} KiB free",
        (layout::RAM_END - layout::RAM_START - free) / 1024,
        free / 1024,
    );

    let (files, recovery) = match files::mount() {
        Ok(mounted) => mounted,
        Err(error) => panic!("cannot use the disk: {error}"),
    };
    let (blocks, free_blocks) = files.space();
    println!("disk: {} KiB, {} KiB free", blocks * 4, free_blocks * 4);
    if recovery == Recovery::Finished {
        println!("disk: recovered the last change from the journal");
    }
    let network = match Network::new() {
        Ok(network) => network,
        Err(error) => {
            println!("cannot use the network: {error}");
            None
        }
    };
    if let Some(network) = &network {
        println!("network: {}", network.stack.mac());
    }
    // Lo que se vaya a repartir empieza a contar aquí: los dispositivos se quedan con sus páginas.
    let free = frames::free_bytes();

    let mut scheduler = Scheduler::new(kernel, files, network);
    let (code, mut files) = match start_shell(&mut scheduler) {
        Ok(()) => scheduler.run(),
        Err(error) => {
            println!("cannot start the shell: {error}");
            (abi::KILLED, scheduler.stop())
        }
    };
    if let Err(error) = files.sync() {
        println!("disk: {error}");
    }
    let leaked = free - frames::free_bytes();
    assert!(leaked == 0, "{leaked} bytes of memory were not returned");
    if code == 0 {
        power::off()
    } else {
        power::fail()
    }
}

fn start_shell(scheduler: &mut Scheduler) -> Result<(), SpawnError> {
    let files = &mut scheduler.files;
    let file = files.lookup(SHELL).map_err(files::call_error)?;
    let home = files.lookup(HOME).and_then(|home| files.entry(home, 0));
    let directory = match home {
        Ok(_) => Path::ROOT.join(HOME)?,
        Err(_) => Path::ROOT,
    };
    let launch = Launch {
        file,
        name: Name::new("shell"),
        arguments: b"",
        parent: None,
        directory,
        output: None,
    };
    scheduler.spawn(&launch).map(drop)
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    println!("kernel panic: {}", info.message());
    if let Some(location) = info.location() {
        println!("  at {location}");
    }
    power::fail()
}
