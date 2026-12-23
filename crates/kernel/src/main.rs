//! El núcleo de Vitrine. Arranca igual en `rv64-machine` y en la placa `virt` de QEMU.

#![no_std]
#![no_main]

mod boot;
mod clock;
mod console;
mod csr;
mod elf;
mod files;
mod frames;
mod global;
mod keyboard;
mod layout;
mod paging;
mod plic;
mod power;
mod process;
mod scheduler;
mod syscall;
mod trap;
mod uart;

use core::panic::PanicInfo;

use console::println;
use paging::KernelSpace;
use scheduler::Scheduler;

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

    let mut scheduler = Scheduler::new(kernel);
    let code = match scheduler.spawn(files::SHELL, b"", None) {
        Ok(_) => scheduler.run(),
        Err(error) => {
            println!("cannot start the shell: {error}");
            drop(scheduler);
            abi::KILLED
        }
    };
    println!("memory: {} KiB free", frames::free_bytes() / 1024);
    if code == 0 {
        power::off()
    } else {
        power::fail()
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
