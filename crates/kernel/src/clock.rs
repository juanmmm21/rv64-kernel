//! El reloj del modo supervisor: la hora y una única alarma.

use crate::csr;

/// Frecuencia de `time` en las dos máquinas.
pub const TICKS_PER_MILLISECOND: usize = 10_000;

pub fn now() -> usize {
    csr::read!("time")
}

pub fn after(milliseconds: usize) -> usize {
    now().saturating_add(milliseconds.saturating_mul(TICKS_PER_MILLISECOND))
}

/// Interrumpe cuando llegue esa hora; `usize::MAX` es nunca. Sustituye a la alarma anterior.
pub fn set_alarm(time: usize) {
    // SAFETY: solo decide cuándo se interrumpe a un programa. El modo M cedió este registro (0x14d,
    // `stimecmp`), que va por número porque el ensamblador pide una extensión para el nombre.
    unsafe { csr::write!("0x14d", time) };
}
