//! Estado global del núcleo sin `static mut`.

use core::cell::RefCell;

/// Un valor que todo el núcleo puede cambiar. Usarlo dos veces a la vez es un fallo que se ve en
/// el momento, no datos corruptos más tarde.
pub struct Global<T>(RefCell<T>);

// SAFETY: solo corre un hart y las interrupciones están apagadas mientras corre el núcleo, así que
// nunca hay dos accesos simultáneos.
unsafe impl<T> Sync for Global<T> {}

impl<T> Global<T> {
    pub const fn new(value: T) -> Global<T> {
        Global(RefCell::new(value))
    }

    pub fn with<R>(&self, action: impl FnOnce(&mut T) -> R) -> R {
        action(&mut self.0.borrow_mut())
    }
}
