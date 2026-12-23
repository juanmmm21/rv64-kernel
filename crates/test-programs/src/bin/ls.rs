//! Lista una carpeta.

#![no_std]
#![no_main]

use runtime::{CallError, entries, entry, open, println};

entry!(main);

fn main(arguments: &str) -> usize {
    let path = if arguments.is_empty() { "." } else { arguments };
    match list(path) {
        Ok(()) => 0,
        Err(error) => {
            println!("ls: {path}: {error}");
            1
        }
    }
}

fn list(path: &str) -> Result<(), CallError> {
    for info in entries(open(path)?) {
        let info = info?;
        let mark = if info.is_directory { "/" } else { "" };
        println!("{} {}{mark}", info.size, info.name.as_str());
    }
    Ok(())
}
