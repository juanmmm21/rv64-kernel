use abi::ProcessState;
use boot_tests::{machine, output, processes, run_until, run_until_idle};
use rv64_core::{Event, Exception, Machine, PowerOff, Privilege, Stop, Trap};

const BUDGET: u64 = 200_000_000;
const TICKS_PER_SECOND: u64 = 10_000_000;

/// Con la terminal esperando la primera orden.
fn at_the_prompt() -> Result<Machine, String> {
    let mut machine = machine()?;
    let (output, stop) = run_until_idle(&mut machine, BUDGET);
    (stop == Stop::Waiting && output.ends_with("\n$ "))
        .then_some(machine)
        .ok_or(format!("la terminal no ha arrancado: {output}"))
}

/// Teclea y devuelve lo que sale hasta que no queda nada que hacer.
fn type_in(machine: &mut Machine, keys: &str) -> String {
    machine.bus.push_input(keys.as_bytes());
    run_until_idle(machine, BUDGET).0
}

/// Teclea y deja la máquina corriendo un rato.
fn type_and_run(machine: &mut Machine, keys: &str, steps: u64) -> String {
    machine.bus.push_input(keys.as_bytes());
    machine.run(steps);
    output(machine)
}

fn names(machine: &Machine) -> Result<Vec<String>, String> {
    let processes = processes(machine)?;
    Ok(processes
        .iter()
        .map(|process| process.name.as_str().to_owned())
        .collect())
}

#[test]
fn a_whole_session_ends_well() {
    let mut machine = machine().unwrap();
    machine
        .bus
        .push_input(b"ls\rcrash\rprimes 100 &\rcount 1\rcount 1 &\rcat nope\rps\rexit\r");
    let (output, stop) = run_until_idle(&mut machine, BUDGET);
    assert_eq!(stop, Stop::PoweredOff(PowerOff::Success));
    // El núcleo comprueba al apagar que ha recuperado toda la memoria.
    assert!(!output.contains("panic"), "{output}");
}

#[test]
fn two_programs_take_turns_of_ten_milliseconds() {
    let mut machine = at_the_prompt().unwrap();
    type_and_run(&mut machine, "primes 60000 &\rprimes 60000 &\r", 3_000_000);
    let mut turns: Vec<(u64, u64)> = Vec::new();
    for _ in 0..20_000_000 {
        machine.step();
        if machine.hart.privilege == Privilege::User {
            let table = machine.hart.csrs.page_table_root().unwrap();
            let now = machine.bus.clint.mtime;
            if turns.last().is_none_or(|(owner, _)| *owner != table) {
                turns.push((table, now));
            }
        }
    }
    assert!(turns.len() >= 15, "{turns:?}");
    // El primero se cogió empezado.
    for turn in turns[1..].windows(3) {
        assert_eq!(turn[0].0, turn[2].0, "solo se turnan dos");
        let length = turn[1].1 - turn[0].1;
        assert!((99_000..102_000).contains(&length), "{length} tics");
    }
}

#[test]
fn a_sleeping_program_leaves_the_processor_alone() {
    let mut machine = at_the_prompt().unwrap();
    let (time, steps) = (machine.bus.clint.mtime, machine.steps());
    let output = type_in(&mut machine, "count 3\r");
    assert_eq!(output, "count 3\ncount: 1\ncount: 2\ncount: 3\n$ ");
    let elapsed = machine.bus.clint.mtime - time;
    assert!((3 * TICKS_PER_SECOND..3 * TICKS_PER_SECOND + 100_000).contains(&elapsed));
    assert!(machine.steps() - steps < 1_000_000);
}

#[test]
fn the_terminal_answers_while_something_works_in_the_background() {
    let mut machine = at_the_prompt().unwrap();
    type_and_run(&mut machine, "primes 1000000 &\r", 5_000_000);
    let answer = type_and_run(&mut machine, "ls\r", 3_000_000);
    assert!(answer.contains("note.txt"), "{answer}");
    assert_eq!(names(&machine).unwrap(), ["shell", "primes"]);
}

#[test]
fn the_process_list_says_what_each_one_is_doing() {
    let mut machine = at_the_prompt().unwrap();
    type_and_run(
        &mut machine,
        "primes 1000000 &\rcount 9 &\rcount 9\r",
        9_000_000,
    );
    assert!(run_until(&mut machine, 2_000_000, |machine, _| {
        machine.hart.privilege == Privilege::User
    }));
    let processes = processes(&machine).unwrap();
    let states: Vec<_> = processes
        .iter()
        .map(|process| (process.name.as_str(), process.state, process.parent))
        .collect();
    let expected = [
        ("shell", ProcessState::Waiting, 0),
        ("primes", ProcessState::Running, 0),
        ("count", ProcessState::Sleeping, 0),
        ("count", ProcessState::Sleeping, 1),
    ];
    assert_eq!(states, expected);
    let running = machine.hart.csrs.page_table_root().unwrap() << 12;
    assert_eq!(processes[1].page_table, running);
    assert!(processes[1].cpu_ticks > processes[0].cpu_ticks);
}

#[test]
fn control_c_ends_the_program_in_front_and_nothing_else() {
    let mut machine = at_the_prompt().unwrap();
    type_and_run(&mut machine, "count 1000 &\rprimes 1000000\r", 10_000_000);
    assert_eq!(names(&machine).unwrap(), ["shell", "count", "primes"]);
    let answer = type_and_run(&mut machine, "\x03", 3_000_000);
    assert_eq!(answer, "^C\n$ ");
    assert_eq!(names(&machine).unwrap(), ["shell", "count"]);
    // Sin nadie delante, solo tira la línea a medias.
    let answer = type_and_run(&mut machine, "exit\x03", 3_000_000);
    assert_eq!(answer, "exit^C\n$ ");
    assert_eq!(names(&machine).unwrap(), ["shell", "count"]);
}

#[test]
fn a_background_program_can_be_killed_but_the_shell_cannot() {
    let mut machine = at_the_prompt().unwrap();
    type_and_run(&mut machine, "primes 1000000 &\r", 5_000_000);
    let answer = type_and_run(&mut machine, "kill 2\r", 5_000_000);
    assert_eq!(answer, "kill 2\n$ ");
    assert_eq!(names(&machine).unwrap(), ["shell"]);
    assert_eq!(
        type_in(&mut machine, "kill 2\r"),
        "kill 2\nkill: no such process\n$ "
    );
    assert_eq!(
        type_in(&mut machine, "kill 1\r"),
        "kill 1\nkill: not allowed\n$ "
    );
}

#[test]
fn there_is_an_end_to_how_many_programs_fit() {
    let mut machine = at_the_prompt().unwrap();
    for _ in 0..15 {
        type_and_run(&mut machine, "count 1000 &\r", 1_000_000);
    }
    assert_eq!(processes(&machine).unwrap().len(), 16);
    let answer = type_and_run(&mut machine, "ls\r", 1_000_000);
    assert_eq!(answer, "ls\nls: too many processes\n$ ");
}

#[test]
fn nothing_typed_is_lost_however_fast_it_comes() {
    let mut machine = at_the_prompt().unwrap();
    let output = type_in(&mut machine, &"cat nope\r".repeat(100));
    assert_eq!(output.matches("cat: nope: no such file").count(), 100);
}

#[test]
fn ps_shows_itself_running() {
    let mut machine = at_the_prompt().unwrap();
    let output = type_in(&mut machine, "ps\r");
    let rows: Vec<Vec<&str>> = output
        .lines()
        .filter(|line| line.contains("KiB"))
        .map(|line| line.split_whitespace().collect())
        .collect();
    assert_eq!(rows.len(), 2, "{output}");
    assert_eq!((rows[0][1], rows[0][6]), ("waiting", "shell"));
    assert_eq!((rows[1][1], rows[1][6]), ("running", "ps"));
}

#[test]
fn whoever_wakes_first_is_not_kept_waiting_by_the_rest() {
    let mut machine = at_the_prompt().unwrap();
    let start = machine.bus.clint.mtime;
    machine.bus.push_input(b"count 1 &\r");
    machine.run(BUDGET);
    // El segundo se duerme medio segundo después, así que despierta más tarde.
    machine.bus.clint.mtime += TICKS_PER_SECOND / 2;
    machine.bus.push_input(b"count 1\r");
    machine.run(BUDGET);
    assert!(!output(&mut machine).contains("count: 1"));
    assert!(machine.skip_to_timer());
    machine.run(BUDGET);
    assert_eq!(output(&mut machine), "count: 1\n");
    let elapsed = machine.bus.clint.mtime - start;
    assert!(elapsed < TICKS_PER_SECOND + 100_000, "{elapsed}");
}

#[test]
fn a_shell_inside_another_keeps_control_c_for_its_own_programs() {
    let mut machine = at_the_prompt().unwrap();
    type_in(&mut machine, "shell\r");
    type_and_run(&mut machine, "primes 1000000\r", 10_000_000);
    assert_eq!(names(&machine).unwrap(), ["shell", "shell", "primes"]);
    type_and_run(&mut machine, "\x03", 3_000_000);
    assert_eq!(names(&machine).unwrap(), ["shell", "shell"]);
    let output = type_in(&mut machine, "exit\r");
    assert_eq!(output, "exit\n$ ");
    assert_eq!(names(&machine).unwrap(), ["shell"]);
}

#[test]
fn a_program_outlives_its_parent_and_leaves_nothing_behind() {
    const KILL: u64 = 7;
    let mut machine = at_the_prompt().unwrap();
    type_in(&mut machine, "shell\r");
    machine.bus.push_input(b"primes 1000000\r");
    // La primera llamada de `primes` se cambia por matar a la terminal que lo arrancó.
    assert!(run_until(&mut machine, BUDGET, |machine, event| {
        matches!(
            event,
            Event::Trapped {
                trap: Trap::Exception(Exception::EnvironmentCall(_)),
                ..
            }
        ) && names(machine).is_ok_and(|names| names.len() == 3)
            && machine.hart.csrs.page_table_root()
                == processes(machine).ok().map(|list| list[2].page_table >> 12)
    }));
    machine.hart.set_register(17, KILL);
    machine.hart.set_register(10, 2);
    machine.run(3_000_000);
    let list = processes(&machine).unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!((list[1].name.as_str(), list[1].parent), ("primes", 0));
    type_in(&mut machine, "kill 3\r");
    assert_eq!(names(&machine).unwrap(), ["shell"]);
}

#[test]
fn a_program_can_wait_for_a_key_with_a_time_limit() {
    let mut machine = at_the_prompt().unwrap();
    let start = machine.bus.clint.mtime;
    assert_eq!(type_in(&mut machine, "key 100\r"), "key 100\n0 keys\n$ ");
    let elapsed = machine.bus.clint.mtime - start;
    assert!((1_000_000..1_100_000).contains(&elapsed), "{elapsed} tics");
    assert_eq!(type_in(&mut machine, "key 0\r"), "key 0\n0 keys\n$ ");
    // Si llega una tecla antes, no espera más.
    type_and_run(&mut machine, "key 5000\r", 1_000_000);
    let start = machine.bus.clint.mtime;
    assert_eq!(type_and_run(&mut machine, "x", 1_000_000), "1 keys\n$ ");
    assert!(machine.bus.clint.mtime - start < 200_000);
}

#[test]
fn a_program_can_ask_for_control_c_as_a_key() {
    let mut machine = at_the_prompt().unwrap();
    type_in(&mut machine, "shell\r");
    type_in(&mut machine, "keep\r");
    assert_eq!(type_in(&mut machine, "\x03"), "^C\n$ ");
    assert_eq!(type_in(&mut machine, "ps\r").matches("shell").count(), 2);
    // Solo vale para él: sus programas se siguen pudiendo parar.
    type_and_run(&mut machine, "count 9\r", 1_000_000);
    assert_eq!(type_in(&mut machine, "\x03"), "^C\n$ ");
    assert_eq!(type_in(&mut machine, "ps\r").matches("shell").count(), 2);
}
