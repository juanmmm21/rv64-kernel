# 0002 — Los programas viajan dentro del núcleo como ejecutables ELF

**Estado:** sustituida por la [0005](0005-los-programas-vienen-del-disco.md) (2026-12-23)

## Contexto

Todavía no hay disco, pero el núcleo ya necesita programas que ejecutar.

## Decisión

- Los programas son binarios aparte (`crates/programs`), no código del núcleo. El `build.rs` del núcleo los compila y los mete en la imagen.
- El núcleo los carga leyendo su ELF, sin fiarse de lo que ponga.
- Lo único que comparten es `crates/abi`: los números de las llamadas y cómo vuelven los errores.

## Consecuencias

- Cuando haya disco cambia de dónde salen los bytes, no cómo se cargan.
- Un programa se compila sin saber nada del núcleo, como si viniera de fuera.
