#!/usr/bin/env bash
#
# Arranca el núcleo en rv64-machine y en QEMU, teclea lo mismo en los dos y comprueba que escriben
# lo mismo, se apagan bien y dejan el disco igual. Sin `ps`: los tiempos de cada uno son suyos.
#
# Después los une con un cable de red, uno en cada máquina, y los pone a hablar.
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

# Nuestra máquina escucha y la de QEMU llama; luego, al revés. Cada una manda 200 000 bytes, y quien
# los recibe los comprueba.
cp "${RESULTS}/our-disk" "${RESULTS}/their-disk"
type_lines() {
  sleep 1.5
  while read -r pause line; do
    sleep "${pause}"
    printf '%s\n' "${line}"
  done
}
OURS='0 network listen 80;accept;pour 200000
1.5 network ping 10.0.0.2;connect 10.0.0.2 81;drink
2 exit'
THEIRS='0.5 network connect 10.0.0.1 80;drink
0 network listen 81;accept;pour 200000
3 exit'
type_lines <<<"${OURS}" | timeout 20 "${RV64}" --network 127.0.0.1:47121,127.0.0.1:47122 \
  --disk "${RESULTS}/our-disk" "${KERNEL}" >"${RESULTS}/ours" &
ours_pid=$!
# Un poco después: así la primera dirección es siempre la nuestra.
(sleep 0.7 && type_lines <<<"${THEIRS}") | (
  sleep 0.7
  exec timeout 20 qemu-system-riscv64 -machine virt -m 128M -bios none -display none \
    -monitor none -serial stdio -global virtio-mmio.force-legacy=false \
    -drive "file=${RESULTS}/their-disk,if=none,format=raw,id=disk" \
    -device virtio-blk-device,drive=disk,bus=virtio-mmio-bus.0 \
    -netdev dgram,id=cable,local.type=inet,local.host=127.0.0.1,local.port=47122,remote.type=inet,remote.host=127.0.0.1,remote.port=47121 \
    -device virtio-net-device,netdev=cable,bus=virtio-mmio-bus.1,mac=02:00:00:00:00:99 \
    -kernel "${KERNEL}"
) >"${RESULTS}/theirs" &
theirs_pid=$!
ours_status=0
theirs_status=0
wait "${ours_pid}" || ours_status=$?
wait "${theirs_pid}" || theirs_status=$?
if [[ ${ours_status} -eq 0 && ${theirs_status} -eq 0 ]] &&
  grep -q '^10.0.0.2 answers' "${RESULTS}/ours" &&
  grep -q '^200000 bytes, 0 wrong' "${RESULTS}/ours" &&
  grep -q '^200000 bytes, 0 wrong' "${RESULTS}/theirs"; then
  echo "✓ hablan por la red"
else
  echo "✗ por la red, aquí salida ${ours_status} y en QEMU ${theirs_status}:"
  cat "${RESULTS}/ours" "${RESULTS}/theirs"
  exit 1
fi
