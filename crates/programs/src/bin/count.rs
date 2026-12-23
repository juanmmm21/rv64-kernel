//! Cuenta segundos. Casi todo el rato duerme.

#![no_std]
#![no_main]

use programs::{entry, println, sleep};

entry!(main);

fn main(arguments: &str) -> usize {
    let seconds = arguments.trim().parse().unwrap_or(5);
    for second in 1..=seconds {
        if sleep(1000).is_err() {
            return 1;
        }
        println!("count: {second}");
    }
    0
}
