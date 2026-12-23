//! El primer programa que arranca el núcleo.

#![no_std]
#![no_main]

use programs::{entry, println};

entry!(main);

fn main() -> usize {
    println!("init: hello from user mode");
    0
}
