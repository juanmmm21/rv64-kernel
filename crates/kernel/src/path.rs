//! Rutas. No hay enlaces, así que `..` se resuelve sobre el texto y el sistema de ficheros solo ve
//! rutas completas.

use abi::{CallError, MAX_PATH, Name};

/// Una ruta completa y sin rodeos: empieza por `/`, y solo la raíz termina en `/`.
#[derive(Clone, Copy)]
pub struct Path {
    bytes: [u8; MAX_PATH],
    length: usize,
}

impl Path {
    pub const ROOT: Path = Path {
        bytes: {
            let mut bytes = [0; MAX_PATH];
            bytes[0] = b'/';
            bytes
        },
        length: 1,
    };

    pub fn as_str(&self) -> &str {
        // Solo se le añaden nombres enteros, que son texto.
        core::str::from_utf8(&self.bytes[..self.length]).unwrap_or("/")
    }

    /// Lo que significa `text` para quien está en esta carpeta.
    pub fn join(&self, text: &str) -> Result<Path, CallError> {
        if text.is_empty() {
            return Err(CallError::NO_SUCH_FILE);
        }
        let mut path = if text.starts_with('/') {
            Path::ROOT
        } else {
            *self
        };
        for name in text.split('/') {
            match name {
                "" | "." => {}
                ".." => path.pop(),
                name => path.push(name)?,
            }
        }
        Ok(path)
    }

    /// Lo último de la ruta.
    pub fn name(&self) -> Name {
        Name::new(self.as_str().rsplit('/').next().unwrap_or_default())
    }

    fn push(&mut self, name: &str) -> Result<(), CallError> {
        if self.length > 1 {
            self.append("/")?;
        }
        self.append(name)
    }

    fn append(&mut self, text: &str) -> Result<(), CallError> {
        let end = self.length + text.len();
        let place = self.bytes.get_mut(self.length..end);
        place
            .ok_or(CallError::TOO_LONG)?
            .copy_from_slice(text.as_bytes());
        self.length = end;
        Ok(())
    }

    fn pop(&mut self) {
        // La carpeta de la raíz es ella misma.
        self.length = self.as_str().rfind('/').unwrap_or(0).max(1);
    }
}
