//! Toca memoria que no es suya, para ver qué hace el núcleo.

#![no_std]
#![no_main]

use programs::{entry, println};

/// Donde empieza el núcleo.
const KERNEL: usize = 0x8000_0000;

entry!(main);

fn main(_: &str) -> usize {
    println!("crash: writing over the kernel");
    // SAFETY: no la hay, y esa es la gracia: el procesador lo impide y el núcleo mata el programa.
    unsafe { core::ptr::with_exposed_provenance_mut::<u8>(KERNEL).write_volatile(0) };
    println!("crash: nobody stopped me");
    0
}
