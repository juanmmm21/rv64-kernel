//! La terminal: lee una orden, arranca el programa y espera a que termine.

#![no_std]
#![no_main]

use abi::CallError;
use programs::{entry, exit, find_file, kill, print, println, read, spawn, wait, write};

const LINE: usize = 120;
const HISTORY: usize = 8;

const CONTROL_C: u8 = 3;
const BACKSPACE: u8 = 8;
const ESCAPE: u8 = 27;
const DELETE: u8 = 127;

entry!(main);

fn main(_: &str) -> usize {
    println!("Type help to see what you can do.");
    let mut keys = Keys::new();
    let mut history = History::new();
    loop {
        let line = read_line(&mut keys, &history);
        history.push(line);
        if let Err(error) = run(line.as_str()) {
            println!(
                "{}: {error}",
                line.as_str().split(' ').next().unwrap_or_default()
            );
        }
    }
}

fn run(line: &str) -> Result<(), CallError> {
    let line = line.trim();
    let (line, background) = match line.strip_suffix('&') {
        Some(line) => (line.trim_end(), true),
        None => (line, false),
    };
    let (name, arguments) = line.split_once(' ').unwrap_or((line, ""));
    let arguments = arguments.trim();
    match name {
        "" => Ok(()),
        "help" => {
            help();
            Ok(())
        }
        "exit" => exit(0),
        "kill" => match arguments.parse() {
            Ok(process) => kill(process),
            Err(_) => {
                println!("usage: kill <id>");
                Ok(())
            }
        },
        _ => {
            let process = spawn(find_file(name)?, arguments, background)?;
            if background {
                println!("[{process}] {name}");
                return Ok(());
            }
            // Si ha acabado mal, ya lo ha contado él, o el núcleo si lo ha matado.
            wait(process)?;
            Ok(())
        }
    }
}

fn help() {
    println!("ls              list the files");
    println!("cat <file>      show a file");
    println!("ps              list the processes");
    println!("kill <id>       end a process");
    println!("primes [limit]  look for prime numbers without rest");
    println!("count [n]       count seconds, asleep most of the time");
    println!("crash           touch memory that belongs to the kernel");
    println!("exit            power the machine off");
    println!("Add & to run a program in the background. Ctrl+C ends the one in front.");
}

#[derive(Clone, Copy)]
struct Line {
    bytes: [u8; LINE],
    length: usize,
}

impl Line {
    const EMPTY: Line = Line {
        bytes: [0; LINE],
        length: 0,
    };

    fn as_str(&self) -> &str {
        // Solo se guardan caracteres ASCII, así que siempre es texto.
        core::str::from_utf8(&self.bytes[..self.length]).unwrap_or_default()
    }

    fn push(&mut self, byte: u8) -> bool {
        let fits = self.length < LINE;
        if fits {
            self.bytes[self.length] = byte;
            self.length += 1;
        }
        fits
    }

    fn pop(&mut self) -> bool {
        let any = self.length > 0;
        self.length -= usize::from(any);
        any
    }
}

/// Las últimas órdenes, la más reciente primero.
struct History {
    lines: [Line; HISTORY],
    length: usize,
}

impl History {
    fn new() -> History {
        History {
            lines: [Line::EMPTY; HISTORY],
            length: 0,
        }
    }

    fn push(&mut self, line: Line) {
        if line.as_str().trim().is_empty() {
            return;
        }
        self.lines.rotate_right(1);
        self.lines[0] = line;
        self.length = (self.length + 1).min(HISTORY);
    }
}

enum Key {
    Byte(u8),
    Up,
    Down,
    Other,
}

/// Lo que llega del teclado, tecla a tecla. Lo que sobra de una lectura es de la siguiente línea.
struct Keys {
    buffer: [u8; 32],
    start: usize,
    end: usize,
}

impl Keys {
    fn new() -> Keys {
        Keys {
            buffer: [0; 32],
            start: 0,
            end: 0,
        }
    }

    fn byte(&mut self) -> u8 {
        while self.start == self.end {
            self.start = 0;
            // Sin teclado no hay nada que hacer aquí.
            self.end = read(&mut self.buffer).unwrap_or_else(|_| exit(1));
        }
        self.start += 1;
        self.buffer[self.start - 1]
    }

    fn next(&mut self) -> Key {
        match self.byte() {
            // Las teclas especiales llegan como `ESC [`, números y una letra final.
            ESCAPE if self.byte() == b'[' => loop {
                match self.byte() {
                    b'A' => return Key::Up,
                    b'B' => return Key::Down,
                    b'0'..=b'9' | b';' => {}
                    _ => return Key::Other,
                }
            },
            ESCAPE => Key::Other,
            byte => Key::Byte(byte),
        }
    }
}

fn read_line(keys: &mut Keys, history: &History) -> Line {
    let mut line = Line::EMPTY;
    // Cuántas órdenes atrás se está mirando; cero es la línea nueva.
    let mut recalled = 0;
    print!("$ ");
    loop {
        match keys.next() {
            Key::Byte(b'\r' | b'\n') => {
                println!("");
                return line;
            }
            Key::Byte(CONTROL_C) => {
                print!("^C\n$ ");
                line = Line::EMPTY;
                recalled = 0;
            }
            Key::Byte(BACKSPACE | DELETE) => {
                if line.pop() {
                    echo(b"\x08 \x08");
                }
            }
            Key::Byte(byte @ b' '..=b'~') => {
                if line.push(byte) {
                    echo(&[byte]);
                }
            }
            Key::Up if recalled < history.length => {
                recalled += 1;
                line = history.lines[recalled - 1];
                redraw(&line);
            }
            Key::Down if recalled > 0 => {
                recalled -= 1;
                line = match recalled {
                    0 => Line::EMPTY,
                    _ => history.lines[recalled - 1],
                };
                redraw(&line);
            }
            Key::Byte(_) | Key::Up | Key::Down | Key::Other => {}
        }
    }
}

fn redraw(line: &Line) {
    // Vuelve al principio y borra la línea entera.
    print!("\r\x1b[2K$ {}", line.as_str());
}

fn echo(bytes: &[u8]) {
    // Si no se puede escribir en la terminal, tampoco hay dónde quejarse.
    if write(bytes).is_err() {
        exit(1);
    }
}
