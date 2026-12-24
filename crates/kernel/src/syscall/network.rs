//! Las llamadas que hablan con otros ordenadores.

use abi::{CallError, Ipv4Address, call};
use tcpip::{Error, SocketId};

use super::{Outcome, check_readable};
use crate::network::{Network, NetworkEvent, call_error};
use crate::paging::BadAddress;
use crate::process::{Process, Wait};

/// Lo más que se mueve en una llamada. Pasa por la pila del núcleo.
const CHUNK: usize = 2048;

/// Por qué no se puede contestar aún, o ya nunca.
enum Pause {
    Until(NetworkEvent),
    Failed(CallError),
}

impl From<CallError> for Pause {
    fn from(error: CallError) -> Pause {
        Pause::Failed(error)
    }
}

impl From<BadAddress> for Pause {
    fn from(error: BadAddress) -> Pause {
        Pause::Failed(error.into())
    }
}

/// Que `WouldBlock` sea esperar a `event`, y lo demás un error.
fn or_wait<T>(result: Result<T, Error>, event: NetworkEvent) -> Result<T, Pause> {
    result.map_err(|error| match error {
        Error::WouldBlock => Pause::Until(event),
        Error::NoAddress => Pause::Until(NetworkEvent::Address),
        error => Pause::Failed(call_error(error)),
    })
}

pub fn handle(
    process: &mut Process,
    network: &mut Network,
    number: usize,
    arguments: [usize; 6],
    waited: Option<Wait>,
) -> Outcome {
    let waited = match waited {
        Some(Wait::Network(event)) => Some(event),
        _ => None,
    };
    let result = attempt(process, network, number, arguments, waited);
    network.flush();
    match result {
        Ok(value) => Outcome::Return(Ok(value)),
        Err(Pause::Until(event)) => Outcome::Retry(Wait::Network(event)),
        Err(Pause::Failed(error)) => Outcome::Return(Err(error)),
    }
}

fn attempt(
    process: &mut Process,
    network: &mut Network,
    number: usize,
    arguments: [usize; 6],
    waited: Option<NetworkEvent>,
) -> Result<usize, Pause> {
    let [first, second, third, ..] = arguments;
    match number {
        call::CONNECT => {
            let socket = match waited {
                Some(NetworkEvent::Connected(socket)) => socket,
                _ => {
                    let opened = network.stack.connect(address(first)?, port(second)?);
                    let socket = or_wait(opened, NetworkEvent::Address)?;
                    network.give(socket, process.id);
                    socket
                }
            };
            let connected = network.stack.is_connected(socket);
            if connected.is_err_and(|error| error != Error::WouldBlock) {
                network.close(socket).map_err(call_error)?;
            }
            or_wait(connected, NetworkEvent::Connected(socket))?;
            Ok(to_number(socket))
        }
        call::LISTEN => {
            let socket = network.stack.listen(port(first)?).map_err(call_error)?;
            network.give(socket, process.id);
            Ok(to_number(socket))
        }
        call::ACCEPT => {
            let listener = network.socket(first, process.id)?;
            let accepted = network.stack.accept(listener);
            let socket = or_wait(accepted, NetworkEvent::Readable(listener))?;
            network.give(socket, process.id);
            Ok(to_number(socket))
        }
        call::SEND => {
            let socket = network.socket(first, process.id)?;
            check_readable(&process.space, second, third)?;
            let mut sent = 0;
            for chunk in process.space.read(second, third) {
                let chunk = chunk?;
                match network.stack.send(socket, chunk) {
                    Ok(count) => {
                        sent += count;
                        if count < chunk.len() {
                            break;
                        }
                    }
                    // Lo que ya ha entrado cuenta; lo demás lo pedirá otra vez.
                    Err(_) if sent > 0 => break,
                    Err(error) => return or_wait(Err(error), NetworkEvent::Writable(socket)),
                }
            }
            Ok(sent)
        }
        call::RECEIVE => {
            let socket = network.socket(first, process.id)?;
            let mut buffer = [0; CHUNK];
            let wanted = third.min(CHUNK);
            // Antes de sacar nada: lo que se lee ya no vuelve.
            process
                .space
                .write_with(second, wanted, |_, _| Ok::<_, BadAddress>(()))?;
            let read = network.stack.read(socket, &mut buffer[..wanted]);
            let count = or_wait(read, NetworkEvent::Readable(socket))?;
            process.space.write(second, &buffer[..count])?;
            Ok(count)
        }
        call::CLOSE => {
            let socket = network.socket(first, process.id)?;
            network.close(socket).map_err(call_error)?;
            Ok(0)
        }
        call::PING => {
            let ping = match waited {
                Some(NetworkEvent::Answered(ping)) => ping,
                _ => or_wait(network.stack.ping(address(first)?), NetworkEvent::Address)?,
            };
            // A uno mismo se contesta en el acto; al resto, cuando vuelva.
            let time = or_wait(network.stack.take_ping(ping), NetworkEvent::Answered(ping))?;
            Ok(time as usize)
        }
        call::NETWORK_INFO => {
            process.space.write(first, &network.info().to_bytes())?;
            Ok(0)
        }
        call::SOCKET_INFO => {
            let info = network.socket_info(first);
            let info = info.ok_or(CallError::NO_SUCH_SOCKET)?;
            process.space.write(second, &info.to_bytes())?;
            Ok(0)
        }
        _ => Err(CallError::UNKNOWN_CALL.into()),
    }
}

fn address(number: usize) -> Result<Ipv4Address, CallError> {
    let bits = u32::try_from(number).map_err(|_| CallError::UNREACHABLE)?;
    Ok(Ipv4Address::from_bits(bits))
}

fn port(number: usize) -> Result<u16, CallError> {
    let port = u16::try_from(number).ok().filter(|port| *port != 0);
    port.ok_or(CallError::BAD_PORT)
}

fn to_number(socket: SocketId) -> usize {
    socket.to_bits() as usize
}
