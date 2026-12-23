//! Enseña el contenido de los ficheros.

#![no_std]
#![no_main]

use programs::{entry, find_file, println, read_file, write};

entry!(main);

fn main(arguments: &str) -> usize {
    if arguments.is_empty() {
        println!("usage: cat <file>...");
        return 1;
    }
    let mut failures = 0;
    for name in arguments.split_whitespace() {
        if let Err(error) = show(name) {
            println!("cat: {name}: {error}");
            failures += 1;
        }
    }
    failures
}

fn show(name: &str) -> Result<(), &'static str> {
    let file = find_file(name).map_err(|_| "no such file")?;
    let mut buffer = [0; 256];
    let mut offset = 0;
    loop {
        let length = read_file(file, offset, &mut buffer).map_err(|_| "cannot be read")?;
        // Un programa volcado en la terminal la llena de basura.
        if offset == 0 && buffer[..length].contains(&0) {
            return Err("is not text");
        }
        if length == 0 {
            return Ok(());
        }
        write(&buffer[..length]).map_err(|_| "cannot be written")?;
        offset += length;
    }
}
