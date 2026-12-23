#!/usr/bin/env bash
#
# Arranca el núcleo en rv64-machine y en QEMU, teclea lo mismo en los dos y comprueba que escriben
# lo mismo, se apagan bien y dejan el disco igual. Sin `ps`: los tiempos de cada uno son suyos.
#
# Requiere qemu-system-riscv64 y el programa `rv64` de rv64-machine: en el PATH, en la variable
# RV64 o compilado en la carpeta de al lado.

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TARGET=riscv64imac-unknown-none-elf
KERNEL="${ROOT}/target/${TARGET}/release/kernel"
NEIGHBOUR="${ROOT}/../rv64-machine/target/release/rv64"
if [[ -z "${RV64:-}" ]]; then
  RV64="$(command -v rv64 || echo "${NEIGHBOUR}")"
fi
if [[ ! -x "${RV64}" ]]; then
  echo "No encuentro rv64: compílalo en rv64-machine con cargo build --release" >&2
  exit 1
fi

(cd "${ROOT}" && cargo build --release --quiet --package kernel --target "${TARGET}")

SESSION='ls /bin
cat note.txt nope
files create a;write a 0 hello;mkdir d;rename a d/b;read d/b 0;remove note.txt
primes 20000 > out
cat out
crash
count 1
count 1 &
kill 1
exit
'

# El puerto serie se vacía al arrancar el núcleo: lo que se teclee antes se pierde.
type_session() {
  sleep 0.5
  printf '%s' "${SESSION}"
}

RESULTS="$(mktemp -d)"
trap 'rm -rf "${RESULTS}"' EXIT
(cd "${ROOT}" && cargo run --quiet --package boot-tests --bin test-disk -- "${RESULTS}/our-disk")
cp "${RESULTS}/our-disk" "${RESULTS}/their-disk"

type_session | timeout 10 "${RV64}" --disk "${RESULTS}/our-disk" "${KERNEL}" >"${RESULTS}/ours" &
ours_pid=$!
type_session | timeout 10 qemu-system-riscv64 -machine virt -m 128M -bios none -display none \
  -monitor none -serial stdio -global virtio-mmio.force-legacy=false \
  -drive "file=${RESULTS}/their-disk,if=none,format=raw,id=disk" \
  -device virtio-blk-device,drive=disk,bus=virtio-mmio-bus.0 -kernel "${KERNEL}" >"${RESULTS}/theirs" &
theirs_pid=$!

ours_status=0
theirs_status=0
wait "${ours_pid}" || ours_status=$?
wait "${theirs_pid}" || theirs_status=$?
ours="$(<"${RESULTS}/ours")"
theirs="$(<"${RESULTS}/theirs")"

if [[ -n "${ours}" && "${ours}" == "${theirs}" && ${ours_status} -eq 0 && ${theirs_status} -eq 0 ]]; then
  echo "✓ iguales"
  echo "${ours}"
  cmp "${RESULTS}/our-disk" "${RESULTS}/their-disk"
  echo "✓ los dos discos quedan iguales"
else
  echo "✗ aquí salida ${ours_status}:"
  echo "${ours}"
  echo "  en QEMU salida ${theirs_status}:"
  echo "${theirs}"
  exit 1
fi
