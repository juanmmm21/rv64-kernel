//! Del encendido al modo supervisor.
//!
//! No hay firmware: la máquina entrega el control en modo M, así que el núcleo prepara lo que
//! solo se puede tocar desde ahí y baja a S para no volver.

use core::arch::{asm, global_asm};

use crate::{csr, kernel_main, layout};

const MSTATUS_MPP_SUPERVISOR: usize = 0b01 << 11;
const MEDELEG_ALL: usize = 0xffff;
const EXCEPTION_ECALL_FROM_SUPERVISOR: usize = 1 << 9;
/// Software, reloj y dispositivos, los tres del modo S.
const MIDELEG_SUPERVISOR: usize = 1 << 1 | 1 << 5 | 1 << 9;
const MENVCFG_STCE: usize = 1 << 63;
const MCOUNTEREN_TIME: usize = 1 << 1;
/// Región desde cero hasta `pmpaddr0`, con lectura, escritura y ejecución.
const PMP_ALL_BELOW: usize = 0b0_1111;

global_asm!(
    ".section .text.start",
    ".globl _start",
    "_start:",
    // Solo hay un hart; si la máquina trae más, los demás se duermen.
    "csrr t0, mhartid",
    "bnez t0, 3f",
    "la sp, __stack_top",
    "la t0, __bss_start",
    "la t1, __bss_end",
    "1:",
    "bgeu t0, t1, 2f",
    "sd zero, 0(t0)",
    "addi t0, t0, 8",
    "j 1b",
    "2:",
    "tail {machine_start}",
    "3:",
    "wfi",
    "j 3b",
    // Todo se cede a S, así que un trap en M es un fallo del arranque. No hay consola de la que
    // fiarse: se apaga con el código 2.
    ".align 2",
    "machine_trap:",
    "li t0, {finisher}",
    "li t1, 0x23333",
    "sw t1, 0(t0)",
    "4:",
    "j 4b",
    machine_start = sym machine_start,
    finisher = const layout::FINISHER,
);

unsafe extern "C" {
    fn machine_trap();
}

extern "C" fn machine_start() -> ! {
    // SAFETY: se ejecuta una sola vez, en modo M y antes que nada más. `mret` salta a
    // `kernel_main`, que no vuelve, con la misma pila.
    unsafe {
        csr::write!("mtvec", machine_trap as *const () as usize);
        // Donde hay protección física, S no puede tocar nada que no se le abra.
        csr::write!("pmpaddr0", usize::MAX >> 10);
        csr::write!("pmpcfg0", PMP_ALL_BELOW);
        csr::write!("medeleg", MEDELEG_ALL & !EXCEPTION_ECALL_FROM_SUPERVISOR);
        csr::write!("mideleg", MIDELEG_SUPERVISOR);
        // S programa su propio reloj y lee la hora sin pasar por M.
        csr::write!("menvcfg", MENVCFG_STCE);
        csr::write!("mcounteren", MCOUNTEREN_TIME);
        csr::write!("mstatus", MSTATUS_MPP_SUPERVISOR);
        csr::write!("mepc", kernel_main as *const () as usize);
        asm!("mret", options(noreturn));
    }
}
