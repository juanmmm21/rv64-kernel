//! El núcleo de Vitrine. Arranca igual en `rv64-machine` y en la placa `virt` de QEMU.

#![no_std]
#![no_main]

mod boot;
mod console;
mod csr;
mod frames;
mod global;
mod layout;
mod paging;
mod power;
mod trap;
mod uart;

use core::panic::PanicInfo;

use console::println;
use paging::KernelSpace;

/// Primer código en modo supervisor.
extern "C" fn kernel_main() -> ! {
    trap::init();
    uart::init();
    frames::init();
    println!("Vitrine");
    println!(
        "memory: {} KiB kernel, {} KiB free",
        (layout::kernel_end() - layout::RAM_START) / 1024,
        frames::free_bytes() / 1024,
    );
    match KernelSpace::new() {
        Ok(space) => space.activate(),
        Err(error) => panic!("cannot map the kernel: {error}"),
    }
    power::off()
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    println!("kernel panic: {}", info.message());
    if let Some(location) = info.location() {
        println!("  at {location}");
    }
    power::fail()
}
