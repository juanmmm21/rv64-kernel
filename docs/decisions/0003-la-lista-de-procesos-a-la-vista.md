# 0003 — La lista de procesos está a la vista, en un formato fijo

**Estado:** aceptada (2026-12-23)

## Contexto

Vitrine enseña desde fuera qué hace el sistema. Qué programa corre y qué memoria tiene se ve en `satp` y en las tablas de páginas, pero el nombre de cada uno y lo que espera solo lo sabe el núcleo, en estructuras que Rust ordena como quiere.

## Decisión

- El núcleo copia lo que sabe de cada proceso en `PROCESS_LIST`, con el formato de `abi::ProcessInfo`, cada vez que cambia.
- Quien mira busca ese símbolo en el ejecutable y lee la memoria, como haría un depurador. No le pregunta nada al núcleo ni le hace gastar una instrucción.
- El núcleo nunca lee esa copia: es un escaparate.

## Consecuencias

- `ps` usa el mismo formato, a través de una llamada al sistema.
- Cambiar `ProcessInfo` obliga a actualizar a la vez el núcleo y quien mira; los dos usan el mismo crate `abi`.
