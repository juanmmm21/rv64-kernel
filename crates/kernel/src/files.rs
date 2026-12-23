//! Los ficheros que viajan dentro del núcleo. Un fichero es su posición en esta lista.

use core::hint::black_box;

pub struct File {
    pub name: &'static str,
    pub contents: &'static [u8],
}

macro_rules! program {
    ($name:literal) => {
        File {
            name: $name,
            contents: include_bytes!(concat!(env!("PROGRAMS"), "/", $name)),
        }
    };
}

macro_rules! text {
    ($name:literal) => {
        File {
            name: $name,
            contents: include_bytes!(concat!("../files/", $name)),
        }
    };
}

/// El programa con el que se habla. Si termina, se apaga la máquina.
pub const SHELL: usize = 0;

static FILES: [File; 9] = [
    program!("shell"),
    program!("cat"),
    program!("count"),
    program!("crash"),
    program!("ls"),
    program!("primes"),
    program!("ps"),
    text!("machine.txt"),
    text!("welcome.txt"),
];

pub fn get(index: usize) -> Option<&'static File> {
    // Sin `black_box`, el compilador revisa los ejecutables al compilar y el núcleo se fía de lo
    // que haya en memoria al arrancar.
    black_box(&FILES).get(index)
}
