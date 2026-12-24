use boot_tests::{Page, machine, pages, run_until, symbol};
use rv64_core::mmu::{PAGE_SIZE, pte};
use rv64_core::{Machine, PowerOff, RAM_BASE, Stop};

const BUDGET: u64 = 1_000_000;
const RAM_END: u64 = RAM_BASE + (128 << 20);

/// Recién encendida la paginación.
fn paged_machine() -> Result<Machine, String> {
    let mut machine = machine()?;
    assert!(run_until(&mut machine, BUDGET, |machine, _| {
        machine.hart.csrs.page_table_root().is_some()
    }));
    Ok(machine)
}

fn page_at(pages: &[Page], address: u64) -> Option<Page> {
    pages.iter().copied().find(|page| page.contains(address))
}

#[test]
fn every_zone_has_only_the_permissions_it_needs() {
    let pages = pages(&paged_machine().unwrap());
    let text_end = symbol("__text_end").unwrap();
    let rodata_end = symbol("__rodata_end").unwrap();
    let guard = symbol("__stack_guard").unwrap();

    let mut address = RAM_BASE;
    while address < RAM_END {
        let page = page_at(&pages, address);
        let expected = match address {
            _ if address == guard => None,
            _ if address < text_end => Some(pte::READ | pte::EXECUTE),
            _ if address < rodata_end => Some(pte::READ),
            _ => Some(pte::READ | pte::WRITE),
        };
        let permissions = pte::READ | pte::WRITE | pte::EXECUTE | pte::USER;
        assert_eq!(
            page.map(|page| page.flags & permissions),
            expected,
            "{address:#x}"
        );
        address += page.map_or(PAGE_SIZE, |page| page.size);
    }
}

#[test]
fn the_kernel_sees_physical_addresses_and_nothing_else() {
    let pages = pages(&paged_machine().unwrap());
    assert!(pages.iter().all(|page| page.address == page.physical));
    let devices: Vec<u64> = pages
        .iter()
        .map(|page| page.address)
        .filter(|address| *address < RAM_BASE)
        .collect();
    assert_eq!(
        devices,
        [
            0x0010_0000,
            0x0c00_0000,
            0x0c00_2000,
            0x0c20_1000,
            0x1000_0000,
            0x1000_1000,
            0x1000_2000,
        ]
    );
    assert!(page_at(&pages, RAM_END).is_none());
}

#[test]
fn a_kernel_stack_overflow_is_caught_by_the_guard_page() {
    let mut machine = paged_machine().unwrap();
    let guard = symbol("__stack_guard").unwrap();
    // Lo que hace cualquier función al entrar, escrito en la primera página de código, que ya no
    // hace falta.
    machine.hart.pc = RAM_BASE;
    let store_in_stack = 0xfe11_3c23_u32; // sd ra, -8(sp)
    machine
        .bus
        .write_ram(machine.hart.pc, &store_in_stack.to_le_bytes())
        .unwrap();
    machine.hart.set_register(2, guard + PAGE_SIZE);
    assert_eq!(machine.run(BUDGET), Stop::PoweredOff(PowerOff::Failure(1)));
    let output = String::from_utf8(machine.bus.take_output()).unwrap();
    let expected = format!(
        "store page fault at {RAM_BASE:#x}, value {:#x}",
        guard + PAGE_SIZE - 8
    );
    assert!(output.contains(&expected), "{output}");
}

#[test]
fn the_kernel_can_explain_itself_even_without_its_page_table() {
    let mut machine = paged_machine().unwrap();
    let root = machine.hart.csrs.page_table_root().unwrap() * PAGE_SIZE;
    // Sin la primera entrada no hay puerto serie ni forma de apagar.
    machine.bus.write_ram(root, &[0; 8]).unwrap();
    assert_eq!(machine.run(BUDGET), Stop::PoweredOff(PowerOff::Failure(1)));
    let output = String::from_utf8(machine.bus.take_output()).unwrap();
    assert!(output.contains("kernel panic: load page fault"), "{output}");
}
