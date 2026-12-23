//! Hace lo que se le pida con ficheros, y cuenta qué ha contestado el núcleo. Las órdenes van
//! separadas por punto y coma.

#![no_std]
#![no_main]

use core::sync::atomic::{AtomicUsize, Ordering};

use runtime::{
    CallError, create_directory, create_file, directory, disk_info, entry, file_info, open,
    println, read_file, remove, rename, resize, set_directory, write_file,
};

/// En memoria estática y a cero, que el núcleo también tiene que dar.
static FAILURES: AtomicUsize = AtomicUsize::new(0);

entry!(main);

fn main(arguments: &str) -> usize {
    for order in arguments.split(';') {
        if let Err(error) = run(order) {
            println!("{}: {error}", order.trim());
            FAILURES.fetch_add(1, Ordering::Relaxed);
        }
    }
    FAILURES.load(Ordering::Relaxed)
}

fn run(order: &str) -> Result<(), CallError> {
    let mut words = order.split_whitespace();
    let mut next = || words.next().unwrap_or_default();
    let (action, path) = (next(), next());
    let number = |text: &str| text.parse().unwrap_or(usize::MAX);
    match action {
        "create" => create_file(path).map(drop),
        "mkdir" => create_directory(path).map(drop),
        "remove" => remove(path),
        "rename" => rename(path, next()),
        "resize" => resize(open(path)?, number(next())),
        "write" => write_file(open(path)?, number(next()), next().as_bytes()),
        // Una escritura de varias páginas, para que cruce de una a otra.
        "fill" => write_file(open(path)?, 0, &[b'x'; 9000]),
        "size" => {
            println!("{path}: {}", file_info(open(path)?)?.size);
            Ok(())
        }
        "read" => {
            let mut buffer = [0; 9000];
            let length = read_file(open(path)?, number(next()), &mut buffer)?;
            match core::str::from_utf8(&buffer[..length.min(40)]) {
                Ok(text) => println!("{path}: {length} {text}"),
                Err(_) => println!("{path}: {length} bytes"),
            }
            Ok(())
        }
        "cd" => set_directory(path),
        "where" => {
            println!("{}", directory(&mut [0; 128])?);
            Ok(())
        }
        "free" => {
            let info = disk_info()?;
            println!("{} of {}", info.free, info.size);
            Ok(())
        }
        // Sigue usando un fichero después de borrarlo.
        "ghost" => {
            let file = open(path)?;
            remove(path)?;
            write_file(file, 0, b"boo")
        }
        _ => Err(CallError::UNKNOWN_CALL),
    }
}
