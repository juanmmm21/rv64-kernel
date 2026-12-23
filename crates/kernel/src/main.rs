//! El núcleo de Vitrine. Arranca igual en `rv64-machine` y en la placa `virt` de QEMU.

#![no_std]
#![no_main]

mod boot;
mod console;
mod csr;
mod elf;
mod frames;
mod global;
mod layout;
mod paging;
mod power;
mod process;
mod syscall;
mod trap;
mod uart;

use core::ops::ControlFlow;
use core::panic::PanicInfo;

use console::println;
use paging::KernelSpace;
use process::Process;
use trap::Trap;

static INIT: &[u8] = include_bytes!(env!("INIT_PROGRAM"));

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

    // Sin `black_box`, el compilador revisa el ejecutable al compilar y el núcleo se fía de lo que
    // haya en memoria al arrancar.
    let finished_well = run("init", core::hint::black_box(INIT), &kernel);
    println!("memory: {} KiB free", frames::free_bytes() / 1024);
    if finished_well {
        power::off()
    } else {
        power::fail()
    }
}

/// Ejecuta un programa hasta que termina. Devuelve si ha acabado bien; que acabe mal es cosa suya
/// y el núcleo sigue.
fn run(name: &'static str, file: &[u8], kernel: &KernelSpace) -> bool {
    let mut process = match Process::load(name, file, kernel) {
        Ok(process) => process,
        Err(error) => {
            println!("{name}: cannot start: {error}");
            return false;
        }
    };
    loop {
        match process.run(kernel) {
            Trap::SystemCall => {
                if let ControlFlow::Break(code) = syscall::handle(&mut process) {
                    println!("{}: exited with code {code}", process.name);
                    return code == 0;
                }
            }
            Trap::Fault { reason, value } => {
                let pc = process.context.pc;
                println!(
                    "{}: killed: {reason} at {pc:#x}, value {value:#x}",
                    process.name
                );
                return false;
            }
        }
    }
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    println!("kernel panic: {}", info.message());
    if let Some(location) = info.location() {
        println!("  at {location}");
    }
    power::fail()
}
