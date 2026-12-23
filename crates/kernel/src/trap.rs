//! Traps en modo supervisor. El núcleo aún no provoca ninguno a propósito: cualquiera es un fallo
//! suyo, y se cuenta antes de apagar en vez de quedarse mudo.

use core::arch::global_asm;

use crate::csr;

const INTERRUPT_BIT: usize = 1 << (usize::BITS - 1);

global_asm!(
    ".align 2",
    "supervisor_trap:",
    // No se vuelve, así que no se guarda nada. La pila se estrena y la traducción se apaga porque
    // pueden ser las culpables; el núcleo vive en sus direcciones físicas y sigue como si nada.
    "csrw satp, zero",
    "sfence.vma",
    "la sp, __stack_top",
    "tail {fatal_trap}",
    fatal_trap = sym fatal_trap,
);

unsafe extern "C" {
    fn supervisor_trap();
}

pub fn init() {
    // SAFETY: `supervisor_trap` está alineado a 4 bytes y no vuelve nunca.
    unsafe { csr::write!("stvec", supervisor_trap as *const () as usize) };
}

extern "C" fn fatal_trap() -> ! {
    let cause = csr::read!("scause");
    let pc = csr::read!("sepc");
    let value = csr::read!("stval");
    panic!("{} at {pc:#x}, value {value:#x}", describe(cause));
}

fn describe(cause: usize) -> &'static str {
    if cause & INTERRUPT_BIT != 0 {
        return "unexpected interrupt";
    }
    match cause {
        0 => "misaligned instruction address",
        1 => "instruction access fault",
        2 => "illegal instruction",
        3 => "breakpoint",
        4 => "misaligned load",
        5 => "load access fault",
        6 => "misaligned store",
        7 => "store access fault",
        8 => "system call from user mode",
        12 => "instruction page fault",
        13 => "load page fault",
        15 => "store page fault",
        _ => "unknown exception",
    }
}
