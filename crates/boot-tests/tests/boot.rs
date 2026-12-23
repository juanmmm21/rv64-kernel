use boot_tests::{machine, run_until};
use rv64_core::{Event, PowerOff, Privilege, Stop};

const BUDGET: u64 = 1_000_000;

#[test]
fn it_greets_and_powers_off() {
    let mut machine = machine().unwrap();
    assert_eq!(machine.run(BUDGET), Stop::PoweredOff(PowerOff::Success));
    let output = String::from_utf8(machine.bus.take_output()).unwrap();
    assert!(output.starts_with("Vitrine\r\nmemory: "), "{output}");
}

#[test]
fn it_drops_to_supervisor_mode_without_a_single_trap() {
    let mut machine = machine().unwrap();
    assert_eq!(machine.hart.privilege, Privilege::Machine);
    let mut trapped = false;
    let dropped = run_until(&mut machine, BUDGET, |machine, event| {
        trapped |= matches!(event, Event::Trapped { .. });
        machine.hart.privilege == Privilege::Supervisor
    });
    assert!(dropped);
    let returned = run_until(&mut machine, BUDGET, |machine, event| {
        trapped |= matches!(event, Event::Trapped { .. });
        machine.hart.privilege != Privilege::Supervisor || machine.power_off().is_some()
    });
    assert!(returned);
    assert_eq!(machine.hart.privilege, Privilege::Supervisor);
    assert_eq!(machine.power_off(), Some(PowerOff::Success));
    assert!(!trapped);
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
