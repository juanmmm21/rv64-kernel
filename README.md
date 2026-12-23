# rv64-kernel

An operating system kernel for RV64 in Rust, written from scratch. It boots with no firmware underneath, on [rv64-machine](https://github.com/juanmmm21/rv64-machine) and on QEMU's `virt` board, from the same binary.

It is the operating system of **Vitrine**, a computer built from scratch to be looked into.

## What it does

The machine hands over control in machine mode, at the first byte of memory. From there the kernel:

1. parks every hart but the first, sets up a stack and clears its static memory;
2. opens physical memory to supervisor mode, delegates traps and interrupts to it, and gives it its own timer;
3. drops to supervisor mode, for good;
4. brings up the serial port, reports the memory it has, and powers the machine off.

```console
$ rv64 target/riscv64imac-unknown-none-elf/release/kernel
Vitrine
memory: 76 KiB kernel, 130996 KiB free
```

## What makes it interesting

- **Nothing underneath.** No OpenSBI, no bootloader, no runtime crate: the first instruction the machine runs is in `boot.rs`, and the kernel has no dependencies.
- **A fault is never silent.** A trap the kernel did not expect prints its cause, address and value, on a fresh stack in case the stack was the problem, and powers off with a failure code.
- **Every unsafe block says why it is sound.** The linter rejects one that does not.

## How it is tested

The tests switch the kernel on inside `rv64-machine`, used as a library, so they check the state of the machine and not only what it prints: that it reaches supervisor mode without a single trap, and that it explains itself when it is sent, halfway through a line, to an address with no memory and with its stack pointer erased.

`scripts/compare-with-qemu.sh` boots the same binary on both machines and checks that they print the same and power off cleanly.

## Usage

```bash
rustup target add riscv64imac-unknown-none-elf
cargo build --release --package kernel --target riscv64imac-unknown-none-elf
```

Run it on `rv64`, the command of rv64-machine, or on QEMU:

```bash
qemu-system-riscv64 -machine virt -bios none -display none -serial stdio \
  -kernel target/riscv64imac-unknown-none-elf/release/kernel
```

## Architecture

```text
rv64-kernel/
├── crates/
│   ├── kernel/
│   │   ├── kernel.ld     memory layout, one page-aligned zone per kind of content
│   │   └── src/
│   │       ├── boot.rs      from power-on to supervisor mode
│   │       ├── trap.rs      traps in supervisor mode
│   │       ├── uart.rs      16550 serial port driver
│   │       ├── console.rs   formatted output
│   │       ├── csr.rs       control register access
│   │       ├── layout.rs    physical addresses
│   │       └── power.rs     power-off
│   └── boot-tests/       boots the kernel on rv64-machine and looks inside
└── scripts/              comparison with QEMU
```

## Development

```bash
cargo test
cargo clippy --package kernel --target riscv64imac-unknown-none-elf -- -D warnings
cargo clippy --package boot-tests --all-targets -- -D warnings
```

## License

MIT
