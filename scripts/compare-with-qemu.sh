#!/usr/bin/env bash
#
# Arranca el núcleo en rv64-machine y en QEMU y comprueba que escriben lo mismo y se apagan bien.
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

RESULTS="$(mktemp -d)"
trap 'rm -rf "${RESULTS}"' EXIT

timeout 10 "${RV64}" "${KERNEL}" </dev/null >"${RESULTS}/ours" &
ours_pid=$!
timeout 10 qemu-system-riscv64 -machine virt -m 128M -bios none -display none \
  -monitor none -serial stdio -kernel "${KERNEL}" </dev/null >"${RESULTS}/theirs" &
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
else
  echo "✗ aquí salida ${ours_status}:"
  echo "${ours}"
  echo "  en QEMU salida ${theirs_status}:"
  echo "${theirs}"
  exit 1
fi
