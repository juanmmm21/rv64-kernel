//! Lista los ficheros.

#![no_std]
#![no_main]

use programs::{entry, files, println};

entry!(main);

fn main(_: &str) -> usize {
    for (_, info) in files() {
        println!("{:>6}  {}", info.size, info.name.as_str());
    }
    0
}
