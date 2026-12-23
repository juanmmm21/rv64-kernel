// La excepción de clippy.toml para los tests no llega a las funciones auxiliares de este fichero.
#![allow(clippy::unwrap_used)]

use boot_tests::{NOTE, disk_image, edit_disk, machine_with, run_until, run_until_idle};
use journaled_fs::inspect::inspect;
use journaled_fs::{Error, Kind};
use rv64_core::{Event, Exception, Machine, PowerOff, Privilege, RAM_BASE, Stop, Trap};

const BUDGET: u64 = 200_000_000;
const A0: usize = 10;
const A7: usize = 17;

/// Arranca con ese disco, teclea y apaga. Devuelve lo que ha salido y cómo queda el disco.
fn session(disk: Vec<u8>, keys: &str) -> (String, Vec<u8>) {
    let mut machine = machine_with(Some(disk)).unwrap();
    machine.bus.push_input(keys.as_bytes());
    machine.bus.push_input(b"exit\r");
    let (output, stop) = run_until_idle(&mut machine, BUDGET);
    assert_eq!(stop, Stop::PoweredOff(PowerOff::Success), "{output}");
    let disk = machine.bus.disk().unwrap().after_power_cut();
    let problems = inspect(&disk).unwrap().problems;
    assert!(problems.is_empty(), "{problems:?}");
    (output, disk)
}

/// Lo que contesta el núcleo a unas órdenes de `files`, línea a línea.
fn answers(orders: &str) -> Vec<String> {
    let (output, _) = session(disk_image().unwrap(), &format!("files {orders}\r"));
    let (_, output) = output.split_once(&format!("files {orders}\n")).unwrap();
    let (output, _) = output.split_once("$ ").unwrap();
    output.lines().map(str::to_owned).collect()
}

fn read_file(disk: &[u8], path: &str) -> Result<Vec<u8>, String> {
    edit_disk(&mut disk.to_vec(), |disk| {
        let file = disk.lookup(path)?;
        let mut contents = vec![0; disk.metadata(file)?.size as usize];
        disk.read(file, 0, &mut contents)?;
        Ok(contents)
    })
}

#[test]
fn what_is_saved_is_there_the_next_time_it_boots() {
    let disk = disk_image().unwrap();
    let (output, disk) = session(disk, "files create a;write a 0 hello;mkdir d\r");
    assert!(!output.contains("recovered"), "{output}");
    let (output, _) = session(disk, "files read a 0;cd d;where\rcat note.txt\r");
    // Se apagó bien, así que no había nada que recuperar.
    assert!(!output.contains("recovered"), "{output}");
    assert!(output.contains("a: 5 hello\n/home/d\n"), "{output}");
    assert!(output.contains(NOTE), "{output}");
}

#[test]
fn paths_are_understood_from_where_the_program_is() {
    let orders = "where;cd ..;where;cd ../..;where;cd bin/./../home;where;read note.txt 8;cd /;\
                  read home//note.txt 11";
    let expected = [
        "/home",
        "/",
        "/",
        "/home",
        "note.txt: 13 on the disk.",
        "",
        "home//note.txt: 10 the disk.",
        "",
    ];
    assert_eq!(answers(orders), expected);
}

#[test]
fn each_refusal_says_why() {
    let orders = "create note.txt;create no/way;mkdir note.txt/x;cd note.txt";
    let expected = [
        "create note.txt: already exists",
        "create no/way: no such file",
        "mkdir note.txt/x: not a directory",
        "cd note.txt: not a directory",
    ];
    assert_eq!(answers(orders), expected);
    let orders = "remove /home;remove /;rename /home /home/x;read /home 0;ghost note.txt";
    let expected = [
        "remove /home: directory not empty",
        "remove /: bad name",
        "rename /home /home/x: cannot go inside itself",
        "read /home 0: is a directory",
        "ghost note.txt: no such file",
    ];
    assert_eq!(answers(orders), expected);
    let orders = "mkdir d;cd d;remove /home/d;create x;resize /home/note.txt 9999999";
    let expected = [
        "create x: no such file",
        "resize /home/note.txt 9999999: file too big",
    ];
    assert_eq!(answers(orders), expected);
}

#[test]
fn a_write_can_span_several_pages_of_the_program() {
    let disk = disk_image().unwrap();
    let (output, disk) = session(disk, "files create big;fill big;read big 0;resize big 3\r");
    assert!(
        output.contains(&format!("big: 9000 {}", "x".repeat(40))),
        "{output}"
    );
    assert_eq!(read_file(&disk, "/home/big").unwrap(), b"xxx");
}

#[test]
fn what_a_program_writes_can_go_to_a_file() {
    let disk = disk_image().unwrap();
    let (output, disk) = session(disk, "primes 100 > out\rcrash > out\rprimes 5\r");
    let expected = "primes: 9 below 25\nprimes: 15 below 50\nprimes: 21 below 75\n\
                    primes: 25 below 100\ncrash: writing over the kernel\n";
    let saved = String::from_utf8(read_file(&disk, "/home/out").unwrap()).unwrap();
    assert_eq!(saved, expected);
    // Que el núcleo haya matado un programa no es cosa del programa: va a la terminal.
    assert!(output.contains("crash: killed"), "{output}");
    assert!(output.contains("primes: 2 below 5"), "{output}");
}

#[test]
fn a_program_writes_where_its_parent_does() {
    let (output, disk) = session(
        disk_image().unwrap(),
        "primes 5 > /home\rshell > out\rprimes 5\rexit\r",
    );
    let saved = String::from_utf8(read_file(&disk, "/home/out").unwrap()).unwrap();
    assert!(saved.contains("primes: 2 below 5\n"), "{saved}");
    assert!(!output.contains("below"), "{output}");
    assert!(output.contains("primes: is a directory\n"), "{output}");
}

#[test]
fn a_full_disk_is_the_problem_of_whoever_fills_it() {
    let mut disk = disk_image().unwrap();
    edit_disk(&mut disk, |disk| {
        let file = disk.create("/home/big", Kind::File)?;
        // Se queda sin sitio para la lista de bloques de un fichero más.
        let mut size = 0;
        while disk.write(file, size, &[1; 4096]).is_ok() {
            size += 4096;
        }
        Ok(())
    })
    .unwrap();
    let (output, _) = session(disk, "primes 100 > out\rprimes 5\r");
    assert!(output.contains("primes: cannot write\n"), "{output}");
    assert!(output.contains("primes: 2 below 5"), "{output}");
}

#[test]
fn without_a_disk_it_says_so_and_stops() {
    let mut broken = disk_image().unwrap();
    broken[12] ^= 1;
    let mut cut = disk_image().unwrap();
    cut.truncate(cut.len() / 2);
    for (disk, reason) in [
        (None, "there is no disk"),
        (Some(vec![0; 1 << 20]), "no file system on the disk"),
        (Some(broken), "no file system on the disk"),
        (Some(cut), "no file system on the disk"),
    ] {
        let mut machine = machine_with(disk).unwrap();
        let (output, stop) = run_until_idle(&mut machine, BUDGET);
        let expected = format!("kernel panic: cannot use the disk: {reason}");
        assert!(output.contains(&expected), "{output}");
        assert_eq!(stop, Stop::PoweredOff(PowerOff::Failure(1)));
    }
}

#[test]
fn a_disk_without_a_shell_cannot_be_used() {
    let mut disk = disk_image().unwrap();
    edit_disk(&mut disk, |disk| disk.rename("/bin/shell", "/bin/other")).unwrap();
    let mut machine = machine_with(Some(disk)).unwrap();
    let (output, stop) = run_until_idle(&mut machine, BUDGET);
    assert!(
        output.contains("cannot start the shell: no such file"),
        "{output}"
    );
    assert_eq!(stop, Stop::PoweredOff(PowerOff::Failure(1)));
}

/// Con un programa a punto de que el núcleo atienda una llamada, para cambiársela.
fn in_a_system_call() -> Machine {
    let mut machine = machine_with(Some(disk_image().unwrap())).unwrap();
    let call = Trap::Exception(Exception::EnvironmentCall(Privilege::User));
    assert!(run_until(&mut machine, 10_000_000, |_, event| {
        matches!(event, Event::Trapped { trap, .. } if trap == call)
    }));
    machine.bus.take_output();
    machine
}

fn call(machine: &mut Machine, number: u64, arguments: &[u64]) -> i64 {
    machine.hart.set_register(A7, number);
    for (index, argument) in arguments.iter().enumerate() {
        machine.hart.set_register(A0 + index, *argument);
    }
    assert!(run_until(machine, 10_000_000, |machine, _| {
        machine.hart.privilege == Privilege::User
    }));
    machine.hart.register(A0) as i64
}

#[test]
fn file_calls_do_not_trust_the_addresses_they_are_given() {
    const OPEN: u64 = 10;
    const FILE_READ: u64 = 13;
    const FILE_WRITE: u64 = 14;
    const ENTRY: u64 = 18;
    const DIRECTORY: u64 = 20;
    const BAD_ADDRESS: i64 = -2;
    const CODE: u64 = 0x4000_0000;
    let note = edit_disk(&mut disk_image().unwrap(), |disk| {
        disk.lookup("/home/note.txt")
    });
    let note = note.unwrap().to_bits();
    let cases: [(u64, &[u64], i64); 9] = [
        (OPEN, &[RAM_BASE, 8], BAD_ADDRESS),
        (OPEN, &[CODE, 129], -8),
        (FILE_READ, &[note, 0, RAM_BASE, 8], BAD_ADDRESS),
        // Su propio código, que no puede cambiar.
        (FILE_READ, &[note, 0, CODE, 8], BAD_ADDRESS),
        // Pasado el final no hay nada que escribir, así que da igual dónde.
        (FILE_READ, &[note, u64::MAX, RAM_BASE, 8], 0),
        (FILE_WRITE, &[note, 0, RAM_BASE, 8], BAD_ADDRESS),
        (FILE_WRITE, &[note, 0, CODE, u64::MAX], BAD_ADDRESS),
        (ENTRY, &[1, 0, RAM_BASE], BAD_ADDRESS),
        (DIRECTORY, &[RAM_BASE, 128], BAD_ADDRESS),
    ];
    for (number, arguments, expected) in cases {
        let mut machine = in_a_system_call();
        let before = machine.bus.ram(RAM_BASE, 64).unwrap().to_vec();
        let result = call(&mut machine, number, arguments);
        assert_eq!(result, expected, "{number} {arguments:x?}");
        assert_eq!(machine.bus.ram(RAM_BASE, 64).unwrap(), before);
        let disk = machine.bus.disk().unwrap().contents();
        assert_eq!(read_file(disk, "/home/note.txt").unwrap(), NOTE.as_bytes());
    }
}

/// Un fichero que se sustituye por otro mientras se corta la corriente cada poco: al volver a
/// arrancar está siempre uno de los dos, entero.
#[test]
fn the_power_can_go_at_any_time() {
    let mut machine = machine_with(Some(disk_image().unwrap())).unwrap();
    let keys = "files create new;fill new;rename new note.txt;mkdir d\r";
    machine.bus.push_input(keys.as_bytes());
    let mut cuts = Vec::new();
    while machine.run(4_000) == Stop::Budget {
        let disk = machine.bus.disk().unwrap().after_power_cut();
        if cuts.last() != Some(&disk) {
            cuts.push(disk);
        }
    }
    assert!(cuts.len() >= 5, "{}", cuts.len());
    let mut recovered = 0;
    let mut replaced = 0;
    for disk in cuts {
        let (output, disk) = session(disk, "cat note.txt\r");
        recovered += usize::from(output.contains("disk: recovered"));
        let note = read_file(&disk, "/home/note.txt").unwrap();
        if note != NOTE.as_bytes() {
            assert!(note == [b'x'; 9000]);
            replaced += 1;
        }
        let folder = edit_disk(&mut disk.clone(), |disk| match disk.lookup("/home/d") {
            Err(Error::NotFound) => Ok(false),
            found => found.map(|_| true),
        });
        assert!(
            !folder.unwrap() || note.len() == 9000,
            "han pasado en desorden"
        );
    }
    assert!(recovered > 0 && replaced > 0, "{recovered} {replaced}");
}
