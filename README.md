# rv64-kernel

An operating system kernel for RV64 in Rust, written from scratch. It boots with no firmware underneath, on [rv64-machine](https://github.com/juanmmm21/rv64-machine) and on QEMU's `virt` board, from the same binary.

It is the operating system of **Vitrine**, a computer built from scratch to be looked into.

## What it does

The machine hands over control in machine mode, at the first byte of memory. From there the kernel:

1. parks every hart but the first, sets up a stack and clears its static memory;
2. opens physical memory to supervisor mode, delegates traps and interrupts to it, and gives it its own timer;
3. drops to supervisor mode, for good;
4. turns on virtual memory, giving each part of itself only the permissions it needs;
5. finds the disk, mounts its file system and finishes whatever a power cut left halfway;
6. finds the network card, if there is one, and looks for a free address on the wire;
7. starts `/bin/shell` in user mode, and from then on shares the processor among the programs it launches;
8. when the shell exits, saves the disk, checks that all the memory came back and powers the machine off.

```console
$ cargo run --package boot-tests --bin test-disk -- disk.img
$ rv64 --disk disk.img target/riscv64imac-unknown-none-elf/release/kernel
Vitrine
memory: 464 KiB kernel, 130608 KiB free
disk: 1024 KiB, 780 KiB free
ready
$ primes 20000 > out
$ cat out
primes: 669 below 5000
primes: 1229 below 10000
primes: 1754 below 15000
primes: 2262 below 20000
$ crash
crash: writing over the kernel
crash: killed: store page fault at 0x4000002a, value 0x80000000
$ exit
```

The programs here are the bare minimum to test the kernel. The ones meant for people, with a proper shell, an editor and a game, are in [rv64-userland](https://github.com/juanmmm21/rv64-userland).

## What makes it interesting

- **Nothing underneath.** No OpenSBI, no bootloader, no runtime crate: the first instruction the machine runs is in `boot.rs`, and the only crates the kernel does not carry itself are its file system, [journaled-filesystem](https://github.com/juanmmm21/journaled-filesystem), and its TCP/IP stack, [tcpip-stack](https://github.com/juanmmm21/tcpip-stack), also written for this computer.
- **Running a program is a function call.** `enter_user` drops to user mode and returns when the program asks for something or fails. One kernel stack, and no kernel state left halfway ([decision 0001](docs/decisions/0001-un-programa-es-una-llamada.md)).
- **Programs take turns.** Each runs for 10 ms at most. One that waits for a key, a while or another program leaves the processor, and with nobody ready the machine sleeps until an interrupt.
- **The power can go at any time.** Every change to the disk happens whole or not at all. After a cut, the next boot finishes it from the journal and says so.
- **No open files.** Programs use a file by its number, and there is nothing to close: the kernel keeps no state for it. The number stops working when the file is deleted, even if its place is reused ([decision 0005](docs/decisions/0005-los-programas-vienen-del-disco.md)).
- **It talks to other computers.** Programs connect, listen, send and receive with ordinary system calls that wait for as long as it takes. A connection belongs to the program that opened it and is closed when that program ends, however it ends ([decision 0006](docs/decisions/0006-una-conexion-es-de-su-programa.md)).
- **Programs are walled in.** Each has its own address space. One that touches anything else is killed, and the kernel says why and carries on.
- **The kernel trusts nothing it is handed.** Addresses in system calls are looked up in the program's own page table, and a malformed executable is an error message.
- **It can be watched from outside.** The kernel leaves its process list, its address and its connections in memory in a fixed format, so whoever runs the machine can read it without asking ([decision 0003](docs/decisions/0003-la-lista-de-procesos-a-la-vista.md)).
- **No memory is both writable and executable,** in the kernel or in a program. The type that describes permissions cannot express it.
- **A fault is never silent.** A trap the kernel did not expect prints its cause, address and value, on a fresh stack and with paging off in case either was the problem, and powers off with a failure code.
- **Every unsafe block says why it is sound.** The linter rejects one that does not.

## How it is tested

The tests switch the kernel on inside `rv64-machine`, used as a library, so they check the state of the machine and not only what it prints: the permissions of every mapped page, the registers a program gets back after a system call, the free memory left when it ends. They also break things on purpose: they send the kernel to an address with no memory, erase its page table, overflow its stack, make a program jump into the kernel or pass it bad addresses, and boot with damaged executables, damaged disks or none. They cut the power at every write of a session, boot again from what was left and check that each file is the old one or the new one, never a mix. They join several computers with one wire and make them talk, unplug one and stop programs halfway through a connection. And they type: whole sessions, with the clock, the turns and Ctrl+C under control, because time in rv64-machine comes from the instructions it runs.

`scripts/compare-with-qemu.sh` boots the same binary on both machines, types the same session into both and checks that they print the same, power off cleanly and leave identical disks. Then it joins the two with a network cable and has them talk, each one listening in turn.

## Usage

```bash
rustup target add riscv64imac-unknown-none-elf
cargo build --release --package kernel --target riscv64imac-unknown-none-elf
```

It needs a disk with a `/bin/shell`. The one from the tests will do:

```bash
cargo run --package boot-tests --bin test-disk -- disk.img
```

Run it on `rv64`, the command of rv64-machine, as above, or on QEMU:

```bash
qemu-system-riscv64 -machine virt -bios none -display none -serial stdio \
  -global virtio-mmio.force-legacy=false \
  -drive file=disk.img,if=none,format=raw,id=disk \
  -device virtio-blk-device,drive=disk,bus=virtio-mmio-bus.0 \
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
│   │       ├── virtio.rs    what every virtio device has in common
│   │       ├── disk.rs      virtio block device
│   │       ├── network.rs   virtio network card, and whose each connection is
│   │       ├── files.rs     the mounted file system
│   │       ├── path.rs      paths, from where each program is
│   │       ├── elf.rs       executable files
│   │       ├── syscall/     system calls
│   │       └── ...          serial port, interrupts, clock, console, power-off
│   ├── abi/              what the kernel and the programs agree on
│   ├── runtime/          what every program needs: start-up, system calls, text, linker script
│   ├── test-programs/    small programs that exercise the kernel
│   └── boot-tests/       boots the kernel on rv64-machine and looks inside
├── docs/decisions/       why it is built this way (in Spanish)
└── scripts/              comparison with QEMU
```

## Development

```bash
cargo test
cargo clippy --package kernel --target riscv64imac-unknown-none-elf -- -D warnings
cargo clippy --package runtime --package test-programs --target riscv64imac-unknown-none-elf -- -D warnings
cargo clippy --package abi --package boot-tests --all-targets -- -D warnings
```

## License

MIT
