//! El paso entre el núcleo y los programas.
//!
//! Para el núcleo, ejecutar un programa es llamar a una función: `enter_user` baja a modo usuario
//! y vuelve cuando el programa necesita algo o falla. `sscratch` guarda el contexto del programa
//! mientras corre y cero mientras corre el núcleo, y así se sabe de quién es cada trap. El núcleo
//! no provoca ninguno a propósito: si es suyo, se cuenta antes de apagar.

use core::arch::global_asm;
use core::array;
use core::mem::offset_of;

use crate::csr;

const INTERRUPT_BIT: usize = 1 << (usize::BITS - 1);
const SYSTEM_CALL: usize = 8;
/// Reloj y dispositivos, los dos del modo S.
const SIE_TIMER_AND_DEVICES: usize = 1 << 5 | 1 << 9;

const SP: usize = 2;
const A0: usize = 10;
const A7: usize = 17;

/// Los registros de un programa parado.
#[repr(C)]
pub struct Context {
    /// Pila del núcleo a la que volver. Solo la usa el ensamblador.
    kernel_stack: usize,
    pub pc: usize,
    /// Por su número. El primero no se usa: `x0` es siempre cero.
    registers: [usize; 32],
}

impl Context {
    pub fn new(entry: usize, stack: usize, arguments: [usize; 2]) -> Context {
        let mut registers = [0; 32];
        registers[SP] = stack;
        registers[A0..A0 + arguments.len()].copy_from_slice(&arguments);
        Context {
            kernel_stack: 0,
            pc: entry,
            registers,
        }
    }

    pub fn call_number(&self) -> usize {
        self.registers[A7]
    }

    pub fn arguments(&self) -> [usize; 6] {
        array::from_fn(|index| self.registers[A0 + index])
    }

    /// Deja el resultado y pasa a la instrucción siguiente al `ecall`, que siempre ocupa 4 bytes.
    pub fn finish_call(&mut self, result: usize) {
        self.registers[A0] = result;
        self.pc = self.pc.wrapping_add(4);
    }
}

/// Por qué se ha parado un programa.
#[derive(Clone, Copy, Debug)]
pub enum Trap {
    SystemCall,
    /// El reloj o un dispositivo. El programa no tiene nada que ver.
    Interrupt,
    Fault {
        reason: &'static str,
        value: usize,
    },
}

global_asm!(
    ".align 2",
    "enter_user_context:",
    // Lo que el núcleo espera encontrar igual a la vuelta.
    "addi sp, sp, -112",
    "sd ra, 0(sp)",
    ".irp number, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11",
    "sd s\\number, 8 + 8 * \\number(sp)",
    ".endr",
    "sd sp, {kernel_stack}(a0)",
    "csrw sscratch, a0",
    "ld t0, {pc}(a0)",
    "csrw sepc, t0",
    ".irp number, 1, 2, 3, 4, 5, 6, 7, 8, 9, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, \
     24, 25, 26, 27, 28, 29, 30, 31",
    "ld x\\number, {registers} + 8 * \\number(a0)",
    ".endr",
    "ld a0, {registers} + 8 * 10(a0)",
    "sret",
    "",
    ".align 2",
    "supervisor_trap:",
    "csrrw a0, sscratch, a0",
    "beqz a0, 1f",
    ".irp number, 1, 2, 3, 4, 5, 6, 7, 8, 9, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, \
     24, 25, 26, 27, 28, 29, 30, 31",
    "sd x\\number, {registers} + 8 * \\number(a0)",
    ".endr",
    "csrrw t0, sscratch, zero",
    "sd t0, {registers} + 8 * 10(a0)",
    "csrr t0, sepc",
    "sd t0, {pc}(a0)",
    "ld sp, {kernel_stack}(a0)",
    ".irp number, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11",
    "ld s\\number, 8 + 8 * \\number(sp)",
    ".endr",
    "ld ra, 0(sp)",
    "addi sp, sp, 112",
    "ret",
    // Un fallo del núcleo. No se vuelve, así que no se guarda nada. La pila se estrena y la
    // traducción se apaga porque pueden ser las culpables; el núcleo vive en sus direcciones
    // físicas y sigue como si nada.
    "1:",
    "csrw satp, zero",
    "sfence.vma",
    "la sp, __stack_top",
    "tail {fatal_trap}",
    kernel_stack = const offset_of!(Context, kernel_stack),
    pc = const offset_of!(Context, pc),
    registers = const offset_of!(Context, registers),
    fatal_trap = sym fatal_trap,
);

unsafe extern "C" {
    fn supervisor_trap();
    fn enter_user_context(context: *mut Context);
}

pub fn init() {
    // SAFETY: `supervisor_trap` está alineado a 4 bytes. Con `sstatus` a cero, `sret` baja a modo
    // usuario y el núcleo corre con las interrupciones apagadas; solo paran a los programas.
    unsafe {
        csr::write!("sscratch", 0);
        csr::write!("stvec", supervisor_trap as *const () as usize);
        csr::write!("sie", SIE_TIMER_AND_DEVICES);
        csr::write!("sstatus", 0);
    }
}

/// Ejecuta un programa, con su espacio de direcciones ya activo, hasta que se pare.
pub fn enter_user(context: &mut Context) -> Trap {
    // SAFETY: a la vuelta, `supervisor_trap` deja la pila y los registros del núcleo como estaban.
    // El programa no puede tocar otra memoria que la suya.
    unsafe { enter_user_context(context) };
    let cause = csr::read!("scause");
    match cause {
        _ if cause & INTERRUPT_BIT != 0 => Trap::Interrupt,
        SYSTEM_CALL => Trap::SystemCall,
        _ => Trap::Fault {
            reason: describe(cause),
            value: csr::read!("stval"),
        },
    }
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
        12 => "instruction page fault",
        13 => "load page fault",
        15 => "store page fault",
        _ => "unknown exception",
    }
}
