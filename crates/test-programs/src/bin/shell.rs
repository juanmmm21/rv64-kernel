//! Lo justo para probar el núcleo tecleando: arranca programas y espera a que terminen. La de verdad
//! está en rv64-userland.

#![no_std]
#![no_main]

use runtime::{
    CANNOT_WRITE, CallError, Launch, create_file, entry, exit, keep_control_c, kill, open, print,
    println, read, read_for, spawn, wait, write,
};

const CONTROL_C: u8 = 3;

entry!(main);

fn main(_: &str) -> usize {
    println!("ready");
    loop {
        let mut line = [0; 120];
        let line = read_line(&mut line);
        if let Err(error) = run(line) {
            println!("{}: {error}", line.split(' ').next().unwrap_or_default());
        }
    }
}

fn run(line: &str) -> Result<(), CallError> {
    let (line, background) = match line.trim().strip_suffix('&') {
        Some(line) => (line.trim_end(), true),
        None => (line.trim(), false),
    };
    let (line, output) = match line.split_once(" > ") {
        Some((line, path)) => (line, Some(open(path).or_else(|_| create_file(path))?)),
        None => (line, None),
    };
    let (name, arguments) = line.split_once(' ').unwrap_or((line, ""));
    match name {
        "" => Ok(()),
        "exit" => exit(0),
        "kill" => kill(arguments.parse().unwrap_or(0)),
        "keep" => keep_control_c(true),
        "key" => {
            let mut buffer = [0; 8];
            let timeout = arguments.parse().unwrap_or(0);
            println!("{} keys", read_for(&mut buffer, timeout)?);
            Ok(())
        }
        _ => {
            let mut path = [0; 40];
            let path = program_path(name, &mut path).ok_or(CallError::TOO_LONG)?;
            let process = spawn(path, arguments, Launch { background, output })?;
            if background {
                println!("[{process}] {name}");
            } else if wait(process)? == CANNOT_WRITE {
                println!("{name}: cannot write");
            }
            Ok(())
        }
    }
}

fn program_path<'a>(name: &str, buffer: &'a mut [u8]) -> Option<&'a str> {
    let folder = if name.contains('/') { "" } else { "/bin/" };
    let length = folder.len() + name.len();
    let place = buffer.get_mut(..length)?;
    place[..folder.len()].copy_from_slice(folder.as_bytes());
    place[folder.len()..].copy_from_slice(name.as_bytes());
    core::str::from_utf8(place).ok()
}

fn read_line(line: &mut [u8]) -> &str {
    print!("$ ");
    let mut length = 0;
    loop {
        let mut key = [0];
        // Sin teclado o sin terminal no hay nada que hacer aquí.
        if read(&mut key).is_err() {
            exit(1);
        }
        match key[0] {
            b'\r' | b'\n' => {
                println!("");
                return core::str::from_utf8(&line[..length]).unwrap_or_default();
            }
            CONTROL_C => {
                print!("^C\n$ ");
                length = 0;
            }
            byte @ b' '..=b'~' if length < line.len() => {
                line[length] = byte;
                length += 1;
                if write(&[byte]).is_err() {
                    exit(1);
                }
            }
            _ => {}
        }
    }
}
