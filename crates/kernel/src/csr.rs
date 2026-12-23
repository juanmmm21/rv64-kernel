//! Acceso a los registros de control.

macro_rules! read {
    ($name:literal) => {{
        let value: usize;
        // SAFETY: leer un registro de control no toca la memoria.
        unsafe { core::arch::asm!(concat!("csrr {}, ", $name), out(reg) value, options(nomem, nostack)) };
        value
    }};
}

/// Cambia un registro de control. Hay que llamarlo dentro de `unsafe`: puede cambiar el modo, los
/// permisos de memoria o a dónde saltan los traps.
macro_rules! write {
    ($name:literal, $value:expr) => {
        core::arch::asm!(concat!("csrw ", $name, ", {}"), in(reg) $value, options(nostack))
    };
}

pub(crate) use {read, write};
