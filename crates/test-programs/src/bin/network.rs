//! Hace lo que se le pida por la red, y cuenta qué ha contestado el núcleo. Las órdenes van separadas
//! por punto y coma, y todas usan la última conexión o puerto que se haya abierto.

#![no_std]
#![no_main]

use core::cell::Cell;

use runtime::{
    CallError, Ipv4Address, accept, close, connect, entry, listen, network_info, ping, println,
    receive, send, sleep, sockets, wait_input,
};

entry!(main);

fn main(arguments: &str) -> usize {
    let current = Cell::new(0);
    let mut failures = 0;
    for order in arguments.split(';') {
        if let Err(error) = run(order, &current) {
            println!("{}: {error}", order.trim());
            failures += 1;
        }
    }
    failures
}

fn run(order: &str, current: &Cell<usize>) -> Result<(), CallError> {
    let mut words = order.split_whitespace();
    let mut next = || words.next().unwrap_or_default();
    let number = |text: &str| text.parse().unwrap_or(0);
    let address = |text: &str| text.parse().map_err(|_| CallError::UNREACHABLE);
    let action = next();
    let target = next();
    match action {
        "ping" => {
            let target: Ipv4Address = address(target)?;
            ping(target)?;
            println!("{target} answers");
        }
        "who" => {
            let info = network_info()?;
            match info.address {
                Some(address) => println!("{} {address}", info.mac),
                None => println!("{} no address", info.mac),
            }
        }
        "connect" => current.set(connect(address(target)?, number(next()) as u16)?),
        "listen" => current.set(listen(number(target) as u16)?),
        "accept" => current.set(accept(current.get())?),
        "say" => send(current.get(), target.as_bytes())?,
        "hear" => {
            let mut buffer = [0; 64];
            let count = receive(current.get(), &mut buffer)?;
            match core::str::from_utf8(&buffer[..count]) {
                Ok("") => println!("the end"),
                Ok(text) => println!("heard {text}"),
                Err(_) => println!("heard {count} bytes"),
            }
        }
        // Un chorro de bytes que se puede comprobar al otro lado.
        "pour" => {
            let mut buffer = [0; 5000];
            let total = number(target);
            for start in (0..total).step_by(buffer.len()) {
                let count = buffer.len().min(total - start);
                for (index, byte) in buffer[..count].iter_mut().enumerate() {
                    *byte = pattern(start + index);
                }
                send(current.get(), &buffer[..count])?;
            }
        }
        "drink" => {
            let mut buffer = [0; 5000];
            let mut total = 0;
            let mut wrong = 0;
            loop {
                let count = receive(current.get(), &mut buffer)?;
                if count == 0 {
                    break;
                }
                let bytes = buffer[..count].iter().enumerate();
                wrong += bytes
                    .filter(|(index, byte)| **byte != pattern(total + index))
                    .count();
                total += count;
            }
            println!("{total} bytes, {wrong} wrong");
        }
        "close" => close(current.get())?,
        "wait" => {
            let input = wait_input(current.get(), number(target))?;
            println!("keyboard {} socket {}", input.keyboard, input.socket);
        }
        "sleep" => sleep(number(target))?,
        "list" => {
            for socket in sockets() {
                let state = socket.state.name();
                println!("{state} {} {}", socket.process, socket.local_port);
            }
        }
        // Con una dirección que no es suya.
        "steal" => {
            // SAFETY: no se lee ni se escribe: solo se le da al núcleo, que tiene que rechazarla.
            let kernel = unsafe { core::slice::from_raw_parts(0x8000_0000 as *const u8, 8) };
            send(current.get(), kernel)?;
        }
        "misplace" => {
            // SAFETY: como en `steal`.
            let kernel = unsafe { core::slice::from_raw_parts_mut(0x8000_0000 as *mut u8, 8) };
            receive(current.get(), kernel)?;
        }
        "number" => current.set(number(target)),
        _ => return Err(CallError::UNKNOWN_CALL),
    }
    Ok(())
}

fn pattern(position: usize) -> u8 {
    (position % 251) as u8
}
