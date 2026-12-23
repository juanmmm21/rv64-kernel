//! Enseña un fichero.

#![no_std]
#![no_main]

use runtime::{CallError, entry, open, println, read_file, write};

entry!(main);

fn main(path: &str) -> usize {
    match show(path) {
        Ok(()) => 0,
        Err(error) => {
            println!("cat: {path}: {error}");
            1
        }
    }
}

fn show(path: &str) -> Result<(), CallError> {
    let file = open(path)?;
    let mut buffer = [0; 256];
    let mut offset = 0;
    loop {
        let length = read_file(file, offset, &mut buffer)?;
        if length == 0 {
            return Ok(());
        }
        write(&buffer[..length])?;
        offset += length;
    }
}
