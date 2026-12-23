//! Lo que el núcleo cuenta de sus ficheros y procesos.
//!
//! Se escribe byte a byte, con enteros de 64 bits: lo leen los programas y también quien mira la
//! memoria de la máquina desde fuera, que puede no ser de 64 bits.

/// Nombre corto, de tamaño fijo. Lo que no cabe se corta.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Name([u8; Name::SIZE]);

impl Name {
    pub const SIZE: usize = 24;

    pub fn new(text: &str) -> Name {
        let mut bytes = [0; Name::SIZE];
        let length = text.floor_char_boundary(Name::SIZE);
        bytes[..length].copy_from_slice(&text.as_bytes()[..length]);
        Name(bytes)
    }

    pub fn as_str(&self) -> &str {
        let length = self
            .0
            .iter()
            .position(|byte| *byte == 0)
            .unwrap_or(Name::SIZE);
        // Solo puede no ser texto si quien lee ha dado con una memoria que no era un nombre.
        core::str::from_utf8(&self.0[..length]).unwrap_or("?")
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FileInfo {
    pub name: Name,
    pub size: u64,
}

impl FileInfo {
    pub const SIZE: usize = Name::SIZE + 8;

    pub fn to_bytes(&self) -> [u8; FileInfo::SIZE] {
        let mut bytes = [0; FileInfo::SIZE];
        bytes[..Name::SIZE].copy_from_slice(&self.name.0);
        bytes[Name::SIZE..].copy_from_slice(&self.size.to_le_bytes());
        bytes
    }

    pub fn from_bytes(bytes: &[u8; FileInfo::SIZE]) -> FileInfo {
        let (name, size) = split(bytes);
        let [size] = numbers(size);
        FileInfo { name, size }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ProcessState {
    /// El hueco está libre.
    #[default]
    Free,
    Running,
    /// Puede correr, pero no le toca.
    Ready,
    Sleeping,
    /// Espera a que se teclee algo.
    Reading,
    /// Espera a que termine otro.
    Waiting,
    /// Ha terminado y su padre aún no ha preguntado cómo.
    Finished,
}

impl ProcessState {
    const ALL: [ProcessState; 7] = [
        ProcessState::Free,
        ProcessState::Running,
        ProcessState::Ready,
        ProcessState::Sleeping,
        ProcessState::Reading,
        ProcessState::Waiting,
        ProcessState::Finished,
    ];

    pub fn name(self) -> &'static str {
        match self {
            ProcessState::Free => "free",
            ProcessState::Running => "running",
            ProcessState::Ready => "ready",
            ProcessState::Sleeping => "sleeping",
            ProcessState::Reading => "reading",
            ProcessState::Waiting => "waiting",
            ProcessState::Finished => "finished",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProcessInfo {
    pub name: Name,
    /// Empiezan en 1 y no se repiten.
    pub id: u64,
    /// Cero si no tiene quien le espere.
    pub parent: u64,
    pub state: ProcessState,
    /// Páginas de memoria propias, sin contar las tablas.
    pub pages: u64,
    /// Tiempo de procesador, en tics del reloj de la máquina.
    pub cpu_ticks: u64,
    /// Dirección física de su tabla de páginas.
    pub page_table: u64,
}

impl ProcessInfo {
    pub const SIZE: usize = Name::SIZE + 6 * 8;

    pub fn to_bytes(&self) -> [u8; ProcessInfo::SIZE] {
        let mut bytes = [0; ProcessInfo::SIZE];
        bytes[..Name::SIZE].copy_from_slice(&self.name.0);
        let numbers = [
            self.id,
            self.parent,
            self.state as u64,
            self.pages,
            self.cpu_ticks,
            self.page_table,
        ];
        let (places, _) = bytes[Name::SIZE..].as_chunks_mut::<8>();
        for (place, number) in places.iter_mut().zip(numbers) {
            *place = number.to_le_bytes();
        }
        bytes
    }

    pub fn from_bytes(bytes: &[u8; ProcessInfo::SIZE]) -> ProcessInfo {
        let (name, rest) = split(bytes);
        let [id, parent, state, pages, cpu_ticks, page_table] = numbers(rest);
        let state = usize::try_from(state)
            .ok()
            .and_then(|state| ProcessState::ALL.get(state).copied())
            .unwrap_or_default();
        ProcessInfo {
            name,
            id,
            parent,
            state,
            pages,
            cpu_ticks,
            page_table,
        }
    }
}

fn split(bytes: &[u8]) -> (Name, &[u8]) {
    let (name, rest) = bytes.split_at(Name::SIZE);
    let mut copy = [0; Name::SIZE];
    copy.copy_from_slice(name);
    (Name(copy), rest)
}

fn numbers<const N: usize>(bytes: &[u8]) -> [u64; N] {
    let mut numbers = [0; N];
    let (chunks, _) = bytes.as_chunks::<8>();
    for (number, chunk) in numbers.iter_mut().zip(chunks) {
        *number = u64::from_le_bytes(*chunk);
    }
    numbers
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_process_survives_the_trip() {
        for state in ProcessState::ALL {
            let info = ProcessInfo {
                name: Name::new("primes"),
                id: 1,
                parent: 2,
                state,
                pages: 3,
                cpu_ticks: 4,
                page_table: 5,
            };
            assert_eq!(ProcessInfo::from_bytes(&info.to_bytes()), info);
        }
    }

    #[test]
    fn a_file_survives_the_trip() {
        let info = FileInfo {
            name: Name::new("welcome.txt"),
            size: 1234,
        };
        assert_eq!(FileInfo::from_bytes(&info.to_bytes()), info);
    }

    #[test]
    fn a_long_name_is_cut_between_letters() {
        let name = Name::new("aaaaaaaaaaaaaaaaaaaaaaañ");
        assert_eq!(name.as_str(), "aaaaaaaaaaaaaaaaaaaaaaa");
    }

    #[test]
    fn a_state_that_does_not_exist_is_an_empty_slot() {
        let mut bytes = ProcessInfo::default().to_bytes();
        bytes[Name::SIZE + 16] = 99;
        assert_eq!(ProcessInfo::from_bytes(&bytes).state, ProcessState::Free);
    }
}
