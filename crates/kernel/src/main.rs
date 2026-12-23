//! El núcleo de Vitrine. Arranca igual en `rv64-machine` y en la placa `virt` de QEMU.

#![no_std]
#![no_main]

mod boot;
mod console;
mod csr;
mod layout;
mod power;
mod trap;
mod uart;

use core::panic::PanicInfo;

use console::println;

/// Primer código en modo supervisor.
extern "C" fn kernel_main() -> ! {
    trap::init();
    uart::init();
    println!("Vitrine");
    println!(
        "memory: {} KiB kernel, {} KiB free",
        (layout::kernel_end() - layout::RAM_START) / 1024,
        (layout::RAM_END - layout::kernel_end()) / 1024,
    );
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
