//! Ordenadores enteros en el mismo cable.
#![allow(clippy::unwrap_used)]

use abi::{Ipv4Address, ProcessState, SocketState};
use boot_tests::{Lan, machine, network, processes, run_until_idle};
use rv64_core::{PowerOff, Stop};

fn address(number: u8) -> Ipv4Address {
    Ipv4Address([10, 0, 0, number])
}

/// Con todos encendidos y con dirección.
fn lan(count: u8) -> Lan {
    let mut lan = Lan::new(count).unwrap();
    for index in 0..usize::from(count) {
        lan.wait_for(index, "$ ").unwrap();
    }
    assert!(lan.wait_until(|lan| {
        lan.machines
            .iter()
            .all(|machine| network(machine).unwrap().0.unwrap().address.is_some())
    }));
    lan
}

/// Que se apaguen bien: el núcleo comprueba al irse que no falta memoria.
fn power_off(mut lan: Lan) {
    for index in 0..lan.machines.len() {
        lan.type_in(index, "exit\r");
    }
    assert!(
        lan.wait_until(|lan| {
            lan.machines
                .iter()
                .all(|machine| machine.power_off().is_some())
        }),
        "{:?}",
        lan.outputs
    );
    for (machine, output) in lan.machines.iter().zip(&lan.outputs) {
        assert_eq!(machine.power_off(), Some(PowerOff::Success), "{output}");
    }
}

#[test]
fn each_computer_finds_its_own_address() {
    let lan = lan(3);
    let mut addresses: Vec<_> = lan
        .machines
        .iter()
        .map(|machine| network(machine).unwrap().0.unwrap().address.unwrap())
        .collect();
    addresses.sort();
    assert_eq!(addresses, [address(1), address(2), address(3)]);
    power_off(lan);
}

#[test]
fn they_answer_pings() {
    let mut lan = lan(2);
    lan.type_in(
        1,
        "network ping 10.0.0.1;ping 10.0.0.2;ping 10.0.0.9;ping 8.8.8.8\r",
    );
    lan.wait_for(1, "10.0.0.1 answers\n10.0.0.2 answers\n")
        .unwrap();
    lan.wait_for(1, "ping 10.0.0.9: no computer has that address\n")
        .unwrap();
    lan.wait_for(1, "ping 8.8.8.8: no computer has that address\n")
        .unwrap();
    power_off(lan);
}

#[test]
fn a_ping_right_after_switching_on_waits_for_the_address() {
    let mut lan = Lan::new(2).unwrap();
    lan.type_in(1, "network ping 10.0.0.1;who\r");
    lan.wait_for(1, "10.0.0.1 answers\n02:00:00:00:00:02 10.0.0.2\n")
        .unwrap();
    power_off(lan);
}

#[test]
fn two_programs_talk_and_say_goodbye() {
    let mut lan = lan(2);
    lan.type_in(0, "network listen 4000;accept;hear;say hi;hear\r");
    lan.wait_for(0, "hear\n").unwrap();
    lan.type_in(
        1,
        "network connect 10.0.0.1 4000;list;say hello;hear;close;close\r",
    );
    lan.wait_for(0, "heard hello\nthe end\n").unwrap();
    lan.wait_for(1, "connected ").unwrap();
    // Se ha cerrado una vez; la segunda ya no es suya.
    lan.wait_for(1, "heard hi\nclose: no such connection\n")
        .unwrap();
    power_off(lan);
}

#[test]
fn a_lot_of_bytes_arrive_whole_both_ways() {
    let mut lan = lan(2);
    lan.type_in(0, "network listen 80;accept;pour 300000\r");
    lan.type_in(1, "network connect 10.0.0.1 80;drink\r");
    lan.wait_for(1, "300000 bytes, 0 wrong\n").unwrap();
    lan.type_in(0, "network connect 10.0.0.2 81\r");
    lan.wait_for(0, "nobody is listening there\n").unwrap();
    lan.type_in(1, "network listen 81;accept;pour 100000\r");
    lan.wait_for(1, "pour 100000\n").unwrap();
    lan.type_in(0, "network connect 10.0.0.2 81;drink\r");
    lan.wait_for(0, "100000 bytes, 0 wrong\n").unwrap();
    power_off(lan);
}

#[test]
fn a_program_that_ends_lets_go_of_everything() {
    let mut lan = lan(2);
    lan.type_in(0, "network listen 80;accept;hear\r");
    lan.type_in(1, "network connect 10.0.0.1 80;sleep 60000\r");
    assert!(lan.wait_until(|lan| {
        network(&lan.machines[1])
            .unwrap()
            .1
            .iter()
            .any(|socket| socket.state == SocketState::Connected)
    }));
    let process = network(&lan.machines[1]).unwrap().1[0].process;
    assert!(
        processes(&lan.machines[1])
            .unwrap()
            .iter()
            .any(|other| other.id == process)
    );
    // Ctrl+C, sin que el programa llegue a cerrar nada.
    lan.type_in(1, "\x03");
    lan.wait_for(0, "the end\n").unwrap();
    // El puerto queda libre para el siguiente.
    lan.type_in(0, "network listen 80;list\r");
    lan.wait_for(0, "listening ").unwrap();
    power_off(lan);
}

#[test]
fn someone_waiting_for_the_network_can_be_stopped() {
    for order in ["listen 80;accept", "ping 10.0.0.77", "connect 10.0.0.77 80"] {
        let mut lan = lan(1);
        lan.type_in(0, &format!("network {order}\r"));
        assert!(
            lan.wait_until(|lan| {
                let processes = processes(&lan.machines[0]).unwrap();
                processes
                    .iter()
                    .any(|process| process.state == ProcessState::Networking)
            }),
            "{order}"
        );
        lan.type_in(0, "\x03");
        lan.wait_for(0, "^C\n").unwrap();
        lan.wait_for(0, "$ ").unwrap();
        assert!(network(&lan.machines[0]).unwrap().1.is_empty(), "{order}");
        power_off(lan);
    }
}

#[test]
fn it_waits_for_the_keyboard_and_the_network_at_once() {
    let mut lan = lan(2);
    lan.type_in(
        0,
        "network listen 80;accept;wait 50;wait 100000;hear;wait 100000\r",
    );
    lan.type_in(
        1,
        "network connect 10.0.0.1 80;sleep 500;say hello;sleep 100000\r",
    );
    lan.wait_for(0, "keyboard false socket false\n").unwrap();
    lan.wait_for(0, "keyboard false socket true\nheard hello\n")
        .unwrap();
    lan.type_in(0, "x");
    lan.wait_for(0, "keyboard true socket false\n").unwrap();
    // La tecla la lee la terminal, y con ella delante la orden no existe.
    lan.type_in(0, "\r");
    lan.type_in(1, "\x03");
    power_off(lan);
}

#[test]
fn someone_who_disappears_is_noticed() {
    let mut lan = lan(2);
    lan.type_in(0, "network listen 80;accept;hear\r");
    lan.type_in(1, "network connect 10.0.0.1 80;say hey;sleep 9000000\r");
    lan.wait_for(0, "heard hey\n").unwrap();
    lan.type_in(0, "network number 0;listen 80;accept;hear;hear\r");
    lan.type_in(1, "\x03network connect 10.0.0.1 80;say hey;sleep 9000000\r");
    lan.wait_for(0, "heard hey\n").unwrap();
    lan.unplugged[1] = true;
    lan.wait_for(0, "hear: ").unwrap();
    assert!(lan.outputs[0].starts_with("no answer\n") || lan.outputs[0].starts_with("no computer"));
    lan.type_in(1, "\x03");
    power_off(lan);
}

#[test]
fn programs_cannot_use_what_is_not_theirs() {
    let mut lan = lan(2);
    lan.type_in(0, "network listen 80;accept;sleep 100000 &\r");
    lan.type_in(1, "network connect 10.0.0.1 80;list;steal;sleep 100000\r");
    lan.wait_for(1, "steal: bad address\n").unwrap();
    let socket = network(&lan.machines[0]).unwrap().1[0].socket;
    lan.type_in(
        0,
        &format!("network number {socket};say hi;hear;accept;close;wait 5\r"),
    );
    for order in ["say hi", "hear", "accept", "close", "wait 5"] {
        lan.wait_for(0, &format!("{order}: no such connection\n"))
            .unwrap();
    }
    lan.type_in(0, "network listen 0;listen 70000;connect 10.0.0.2 0\r");
    lan.wait_for(0, "listen 0: bad port\n").unwrap();
    lan.wait_for(0, "connect 10.0.0.2 0: bad port\n").unwrap();
    lan.type_in(1, "\x03");
    power_off(lan);
}

#[test]
fn a_bad_address_does_not_lose_what_arrived() {
    let mut lan = lan(2);
    lan.type_in(0, "network listen 80;accept;wait 100000;misplace;hear\r");
    lan.type_in(1, "network connect 10.0.0.1 80;say hello\r");
    lan.wait_for(0, "misplace: bad address\nheard hello\n")
        .unwrap();
    power_off(lan);
}

#[test]
fn failing_many_times_uses_nothing_up() {
    let mut lan = lan(2);
    lan.type_in(1, "network connect 10.0.0.1 9;list\r");
    // La que no se ha podido hacer ya no está en la lista.
    lan.wait_for(1, "connect 10.0.0.1 9: nobody is listening there\n$ ")
        .unwrap();
    // Y a medias también: más veces que pings caben a la vez.
    for _ in 0..6 {
        lan.type_in(1, "network ping 10.0.0.77\r");
        assert!(lan.wait_until(|lan| {
            let processes = processes(&lan.machines[1]).unwrap();
            processes
                .iter()
                .any(|process| process.state == ProcessState::Networking)
        }));
        lan.type_in(1, "\x03");
        lan.wait_for(1, "^C\n").unwrap();
    }
    lan.type_in(1, "network ping 10.0.0.1\r");
    lan.wait_for(1, "10.0.0.1 answers\n").unwrap();
    power_off(lan);
}

#[test]
fn without_a_card_everything_else_works() {
    let mut machine = machine().unwrap();
    machine
        .bus
        .push_input(b"network who;ping 10.0.0.1;listen 80;wait 5\rexit\r");
    let (output, stop) = run_until_idle(&mut machine, 50_000_000);
    assert_eq!(stop, Stop::PoweredOff(PowerOff::Success), "{output}");
    assert!(!output.contains("network: "), "{output}");
    assert_eq!(
        output.matches(": there is no network card\n").count(),
        4,
        "{output}"
    );
    assert_eq!(network(&machine).unwrap(), (None, Vec::new()));
}
