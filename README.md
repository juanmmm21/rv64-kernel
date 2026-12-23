# rv64-kernel

An operating system kernel for RV64 in Rust, written from scratch. It boots with no firmware underneath, on [rv64-machine](https://github.com/juanmmm21/rv64-machine) and on QEMU's `virt` board, from the same binary.

It is the operating system of **Vitrine**, a computer built from scratch to be looked into.

## What it does

The machine hands over control in machine mode, at the first byte of memory. From there the kernel:

1. parks every hart but the first, sets up a stack and clears its static memory;
2. opens physical memory to supervisor mode, delegates traps and interrupts to it, and gives it its own timer;
3. drops to supervisor mode, for good;
4. turns on virtual memory, giving each part of itself only the permissions it needs;
5. starts a shell in user mode, and from then on shares the processor among the programs it launches;
6. when the shell exits, takes all the memory back and powers the machine off.

```console
$ rv64 target/riscv64imac-unknown-none-elf/release/kernel
Vitrine
memory: 228 KiB kernel, 130844 KiB free
Type help to see what you can do.
$ primes 1000000 &
[2] primes
$ ps
  ID  STATE     MEMORY     CPU  NAME
   1  waiting    32 KiB    0 ms  shell
   2  ready      28 KiB   10 ms  primes
   3  running    28 KiB    0 ms  ps
$ crash
crash: writing over the kernel
crash: killed: store page fault at 0x4000002a, value 0x80000000
$ exit
```

## What makes it interesting

- **Nothing underneath.** No OpenSBI, no bootloader, no runtime crate: the first instruction the machine runs is in `boot.rs`, and the kernel uses no external crate.
- **Running a program is a function call.** `enter_user` drops to user mode and returns when the program asks for something or fails. One kernel stack, and no kernel state left halfway ([decision 0001](docs/decisions/0001-un-programa-es-una-llamada.md)).
- **Programs take turns.** Each runs for 10 ms at most. One that waits for a key, a while or another program leaves the processor, and with nobody ready the machine sleeps until an interrupt.
- **Programs are walled in.** Each has its own address space. One that touches anything else is killed, and the kernel says why and carries on.
- **The kernel trusts nothing it is handed.** Addresses in system calls are looked up in the program's own page table, and a malformed executable is an error message.
- **It can be watched from outside.** The kernel leaves its process list in memory in a fixed format, so whoever runs the machine can read it without asking ([decision 0003](docs/decisions/0003-la-lista-de-procesos-a-la-vista.md)).
- **No memory is both writable and executable,** in the kernel or in a program. The type that describes permissions cannot express it.
- **A fault is never silent.** A trap the kernel did not expect prints its cause, address and value, on a fresh stack and with paging off in case either was the problem, and powers off with a failure code.
- **Every unsafe block says why it is sound.** The linter rejects one that does not.

## How it is tested

The tests switch the kernel on inside `rv64-machine`, used as a library, so they check the state of the machine and not only what it prints: the permissions of every mapped page, the registers a program gets back after a system call, the free memory left when it ends. They also break things on purpose: they send the kernel to an address with no memory, erase its page table, overflow its stack, make a program jump into the kernel or pass it bad addresses, and boot with damaged executables. And they type: whole sessions at the shell, with the clock, the turns and Ctrl+C under control, because time in rv64-machine comes from the instructions it runs.

`scripts/compare-with-qemu.sh` boots the same binary on both machines, types the same session into both and checks that they print the same and power off cleanly.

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
│   │       ├── frames.rs    physical memory, in 4 KiB frames that have an owner
│   │       ├── paging/      Sv39 tables, the kernel's address space and the programs'
│   │       ├── trap.rs      into user mode and back
│   │       ├── process.rs   loading and running a program
│   │       ├── scheduler.rs who runs and who waits
│   │       ├── keyboard.rs  what has been typed and nobody has read
│   │       ├── files.rs     the files carried inside the kernel
│   │       ├── elf.rs       executable files
│   │       ├── syscall.rs   system calls
│   │       └── ...          serial port, interrupts, clock, console, power-off
│   ├── abi/              what the kernel and the programs agree on
│   ├── programs/         the shell and the other programs, built apart and carried inside the kernel
│   └── boot-tests/       boots the kernel on rv64-machine and looks inside
├── docs/decisions/       why it is built this way (in Spanish)
└── scripts/              comparison with QEMU
```

## Development

```bash
cargo test
cargo clippy --package kernel --target riscv64imac-unknown-none-elf -- -D warnings
cargo clippy --package programs --target riscv64imac-unknown-none-elf -- -D warnings
cargo clippy --package abi --package boot-tests --all-targets -- -D warnings
```

## License

MIT
