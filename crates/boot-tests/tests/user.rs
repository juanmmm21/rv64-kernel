use boot_tests::{Page, machine, pages, run_until, symbol};
use rv64_core::mmu::{PAGE_SIZE, pte};
use rv64_core::{Event, Exception, Machine, PowerOff, Privilege, RAM_BASE, Stop, Trap};

const BUDGET: u64 = 1_000_000;
const USER_START: u64 = 0x4000_0000;
const USER_END: u64 = 0x8000_0000;
const STACK_BOTTOM: u64 = USER_END - 4 * PAGE_SIZE;

const A0: usize = 10;
const A1: usize = 11;
const A7: usize = 17;
const WRITE: u64 = 2;

/// Con el primer programa a punto de ejecutar su primera instrucción.
fn in_user_mode() -> Result<Machine, String> {
    let mut machine = machine()?;
    let reached = run_until(&mut machine, BUDGET, |machine, _| {
        machine.hart.privilege == Privilege::User
    });
    reached
        .then_some(machine)
        .ok_or("el núcleo no ha llegado a modo usuario".into())
}

/// Con el programa recién parado en su primera llamada al sistema: el núcleo aún no ha ejecutado
/// nada, así que los registros son todavía los del programa y se pueden cambiar.
fn in_a_system_call() -> Result<Machine, String> {
    let mut machine = in_user_mode()?;
    let call = Trap::Exception(Exception::EnvironmentCall(Privilege::User));
    let reached = run_until(
        &mut machine,
        BUDGET,
        |_, event| matches!(event, Event::Trapped { trap, .. } if trap == call),
    );
    machine.bus.take_output();
    reached
        .then_some(machine)
        .ok_or("el programa no ha llamado al sistema".into())
}

/// Hace la llamada con estos argumentos. Devuelve el resultado y lo que se ha escrito.
fn call(machine: &mut Machine, number: u64, first: u64, second: u64) -> (i64, String) {
    machine.hart.set_register(A7, number);
    machine.hart.set_register(A0, first);
    machine.hart.set_register(A1, second);
    assert!(run_until(machine, BUDGET, |machine, _| {
        machine.hart.privilege == Privilege::User
    }));
    let output = String::from_utf8_lossy(&machine.bus.take_output()).into_owned();
    (machine.hart.register(A0) as i64, output)
}

fn physical(machine: &Machine, address: u64) -> Option<u64> {
    pages(machine)
        .iter()
        .find(|page| page.contains(address))
        .map(|page| page.physical + address - page.address)
}

/// Lo que sale por la terminal hasta que se apaga, y cómo se apaga.
fn finish(machine: &mut Machine, budget: u64) -> (String, Stop) {
    let stop = machine.run(budget);
    let output = String::from_utf8_lossy(&machine.bus.take_output()).into_owned();
    (output, stop)
}

/// La memoria libre antes del primer programa y después del último.
fn free_memory(output: &str) -> Vec<&str> {
    output
        .lines()
        .filter(|line| line.starts_with("memory: "))
        .filter_map(|line| line.rsplit(' ').nth(2))
        .collect()
}

fn assert_nothing_leaked(output: &str) {
    let free = free_memory(output);
    assert!(free.len() == 2 && free[0] == free[1], "{output}");
}

#[test]
fn the_first_program_speaks_and_gives_all_its_memory_back() {
    let (output, stop) = finish(&mut machine().unwrap(), BUDGET);
    assert_eq!(stop, Stop::PoweredOff(PowerOff::Success));
    let expected = "init: hello from user mode\r\ninit: exited with code 0\r\n";
    assert!(output.contains(expected), "{output}");
    assert_nothing_leaked(&output);
}

#[test]
fn a_program_only_reaches_its_own_memory() {
    let machine = in_user_mode().unwrap();
    let pages = pages(&machine);
    let (own, others): (Vec<&Page>, Vec<&Page>) =
        pages.iter().partition(|page| page.allows(pte::USER));
    let inside = |address: u64| (USER_START..USER_END).contains(&address);
    assert!(own.iter().all(|page| inside(page.address)));
    assert!(others.iter().all(|page| !inside(page.address)));
    assert!(
        !own.iter()
            .any(|page| page.allows(pte::WRITE | pte::EXECUTE))
    );

    let stack: Vec<u64> = own
        .iter()
        .filter(|page| page.address >= STACK_BOTTOM - PAGE_SIZE)
        .map(|page| page.address)
        .collect();
    let expected: Vec<u64> = (STACK_BOTTOM..USER_END)
        .step_by(PAGE_SIZE as usize)
        .collect();
    assert_eq!(
        stack, expected,
        "la página de debajo de la pila no se mapea"
    );
}

#[test]
fn a_program_that_jumps_into_the_kernel_is_killed_and_the_kernel_goes_on() {
    let mut machine = in_user_mode().unwrap();
    machine.hart.pc = RAM_BASE;
    let (output, stop) = finish(&mut machine, BUDGET);
    let expected = "init: killed: instruction page fault at 0x80000000, value 0x80000000";
    assert!(output.contains(expected), "{output}");
    assert_nothing_leaked(&output);
    assert_eq!(stop, Stop::PoweredOff(PowerOff::Failure(1)));
}

#[test]
fn a_program_cannot_change_the_page_table() {
    let mut machine = in_user_mode().unwrap();
    let pc = physical(&machine, machine.hart.pc).unwrap();
    let write_satp = 0x1800_1073_u32; // csrw satp, zero
    machine
        .bus
        .write_ram(pc, &write_satp.to_le_bytes())
        .unwrap();
    let (output, _) = finish(&mut machine, BUDGET);
    assert!(
        output.contains("init: killed: illegal instruction"),
        "{output}"
    );
}

#[test]
fn the_kernel_does_not_trust_the_addresses_it_is_given() {
    for (address, length) in [
        (RAM_BASE, 16),
        (0x1000_0000, 1),
        (0, 1),
        (STACK_BOTTOM - 1, 2),
        // Empieza bien y se mete en el núcleo.
        (USER_END - 8, 16),
        (USER_START, u64::MAX),
        (u64::MAX, 2),
        // Más allá de lo que traducen las tablas, donde los índices vuelven a empezar.
        ((1 << 39) + USER_START, 1),
    ] {
        let mut machine = in_a_system_call().unwrap();
        let result = call(&mut machine, WRITE, address, length);
        assert_eq!(result, (-2, String::new()), "{address:#x} {length:#x}");
    }
}

#[test]
fn text_can_cross_from_one_page_to_the_next() {
    let mut machine = in_a_system_call().unwrap();
    let boundary = STACK_BOTTOM + PAGE_SIZE;
    for (address, text) in [(boundary - 3, "tra"), (boundary, "vesía")] {
        let address = physical(&machine, address).unwrap();
        machine.bus.write_ram(address, text.as_bytes()).unwrap();
    }
    let length = "travesía".len() as u64;
    let result = call(&mut machine, WRITE, boundary - 3, length);
    assert_eq!(result, (length as i64, "travesía".into()));
}

#[test]
fn an_unknown_call_is_an_error_and_not_the_end() {
    let mut machine = in_a_system_call().unwrap();
    assert_eq!(call(&mut machine, 999, 0, 0), (-1, String::new()));
}

#[test]
fn a_system_call_changes_nothing_but_its_result() {
    let mut machine = in_a_system_call().unwrap();
    let pc = machine
        .hart
        .csrs
        .read(0x141, Privilege::Supervisor, Default::default());
    let marked = |index: usize| 0x1234_5678_0000_0000 | index as u64;
    let untouched = || (1..32).filter(|index| ![A0, A1, A7].contains(index));
    for index in untouched() {
        machine.hart.set_register(index, marked(index));
    }
    assert_eq!(call(&mut machine, WRITE, USER_START, 0), (0, String::new()));
    for index in untouched() {
        assert_eq!(machine.hart.register(index), marked(index), "x{index}");
    }
    assert_eq!(machine.hart.register(A1), 0);
    assert_eq!(machine.hart.register(A7), WRITE);
    assert_eq!(Ok(machine.hart.pc), pc.map(|pc| pc + 4));
}

#[test]
fn a_kernel_fault_while_serving_a_program_is_still_a_kernel_fault() {
    let mut machine = in_a_system_call().unwrap();
    // Empieza a escribir lo que le ha pedido el programa y entonces se rompe.
    while machine.bus.take_output().is_empty() {
        machine.step();
    }
    machine.hart.pc = 0x4000;
    let (output, stop) = finish(&mut machine, BUDGET);
    assert!(
        output.contains("kernel panic: instruction page fault at 0x4000"),
        "{output}"
    );
    assert_eq!(stop, Stop::PoweredOff(PowerOff::Failure(1)));
}

#[test]
fn a_program_never_sees_what_was_in_memory_before() {
    let mut machine = machine().unwrap();
    let junk = vec![0xaa; 1 << 20];
    machine
        .bus
        .write_ram(symbol("__kernel_end").unwrap(), &junk)
        .unwrap();
    assert!(run_until(&mut machine, BUDGET, |machine, _| {
        machine.hart.privilege == Privilege::User
    }));
    for page in (STACK_BOTTOM..USER_END).step_by(PAGE_SIZE as usize) {
        let address = physical(&machine, page).unwrap();
        let bytes = machine.bus.ram(address, PAGE_SIZE as usize).unwrap();
        assert!(bytes.iter().all(|byte| *byte == 0), "{page:#x}");
    }
}

/// Arranca con el ejecutable de `init` estropeado: cambia los bytes que hay en `offset`.
fn boot_with_broken_program(offset: u64, bytes: &[u8]) -> Result<(String, Stop), String> {
    let mut machine = machine()?;
    let kernel = machine.bus.ram(RAM_BASE, 1 << 20).ok_or("sin RAM")?;
    let position = kernel
        // La firma sola también está en el código del núcleo que la comprueba.
        .windows(8)
        .position(|window| window == b"\x7fELF\x02\x01\x01\0")
        .ok_or("el núcleo no lleva ningún programa")?;
    machine
        .bus
        .write_ram(RAM_BASE + position as u64 + offset, bytes)
        .map_err(|_| "fuera de la RAM")?;
    Ok(finish(&mut machine, 100 * BUDGET))
}

#[test]
fn a_broken_program_is_refused_without_losing_memory() {
    // Las cabeceras de los trozos van detrás de los 64 bytes de la principal, 56 cada una.
    const FIRST: u64 = 64;
    const SECOND: u64 = FIRST + 56;
    let long = |value: u64| value.to_le_bytes();
    for (offset, bytes, reason) in [
        (0, long(0), "not a RISC-V executable"),
        (32, long(u64::MAX), "truncated file"),
        (FIRST + 32, long(u64::MAX), "truncated file"),
        (FIRST + 16, long(RAM_BASE), "address outside user memory"),
        (
            FIRST + 16,
            long(STACK_BOTTOM - PAGE_SIZE),
            "address outside user memory",
        ),
        (FIRST + 40, long(u64::MAX), "address outside user memory"),
        (FIRST + 40, long(0x3000_0000), "out of memory"),
        (SECOND + 16, long(USER_START), "page mapped twice"),
    ] {
        let (output, stop) = boot_with_broken_program(offset, &bytes).unwrap();
        let expected = format!("init: cannot start: {reason}\r\n");
        assert!(output.contains(&expected), "{offset}: {output}");
        assert_nothing_leaked(&output);
        assert_eq!(stop, Stop::PoweredOff(PowerOff::Failure(1)));
    }
    let writable_and_executable = 0b111_u32.to_le_bytes();
    let (output, _) = boot_with_broken_program(FIRST + 4, &writable_and_executable).unwrap();
    assert!(output.contains("both writable and executable"), "{output}");
}
