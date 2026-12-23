//! Lista los procesos.

#![no_std]
#![no_main]

use programs::{entry, println, processes};

const PAGE_KIB: u64 = 4;
const TICKS_PER_MILLISECOND: u64 = 10_000;

entry!(main);

fn main(_: &str) -> usize {
    println!("  ID  STATE     MEMORY     CPU  NAME");
    for info in processes() {
        println!(
            "{:>4}  {:<8} {:>4} KiB {:>4} ms  {}",
            info.id,
            info.state.name(),
            info.pages * PAGE_KIB,
            info.cpu_ticks / TICKS_PER_MILLISECOND,
            info.name.as_str(),
        );
    }
    0
}
