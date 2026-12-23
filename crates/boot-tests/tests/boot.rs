use boot_tests::{machine, run_until, run_until_idle};
use rv64_core::{Event, PowerOff, Privilege, Stop};

const BUDGET: u64 = 1_000_000;

#[test]
fn it_greets_and_powers_off() {
    let mut machine = machine().unwrap();
    machine.bus.push_input(b"exit\r");
    let (output, stop) = run_until_idle(&mut machine, BUDGET);
    assert_eq!(stop, Stop::PoweredOff(PowerOff::Success));
    assert!(output.starts_with("Vitrine\nmemory: "), "{output}");
}

#[test]
fn it_goes_down_to_user_mode_without_a_single_trap() {
    let mut machine = machine().unwrap();
    let mut modes = vec![machine.hart.privilege];
    let mut trapped = false;
    let in_user_mode = run_until(&mut machine, BUDGET, |machine, event| {
        trapped |= matches!(event, Event::Trapped { .. });
        if modes.last() != Some(&machine.hart.privilege) {
            modes.push(machine.hart.privilege);
        }
        machine.hart.privilege == Privilege::User
    });
    assert!(in_user_mode && !trapped);
    let expected = [Privilege::Machine, Privilege::Supervisor, Privilege::User];
    assert_eq!(modes, expected);
}

#[test]
fn a_broken_kernel_says_what_happened() {
    let mut machine = machine().unwrap();
    // Cuando ya ha empezado a escribir, se le manda a ejecutar donde no hay memoria.
    assert!(run_until(&mut machine, BUDGET, |machine, _| {
        machine.hart.privilege == Privilege::Supervisor && machine.steps() > 0
    }));
    let mut output = Vec::new();
    while output.is_empty() {
        machine.step();
        output = machine.bus.take_output();
    }
    machine.hart.pc = 0x4000_0000;
    machine.hart.set_register(2, 0);
    assert_eq!(machine.run(BUDGET), Stop::PoweredOff(PowerOff::Failure(1)));
    let output = String::from_utf8(machine.bus.take_output()).unwrap();
    assert!(
        output.contains("kernel panic: instruction access fault at 0x40000000, value 0x40000000"),
        "{output}"
    );
}
