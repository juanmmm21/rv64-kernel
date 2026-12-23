# 0005 — Los programas vienen del disco y se escriben contra `runtime`

**Estado:** aceptada (2026-12-23). Sustituye a la [0002](0002-los-programas-viajan-en-la-imagen.md)

## Contexto

Con disco ya no hace falta meter los programas en la imagen del núcleo, y los que usa la gente crecen por su cuenta: terminal, editor, juegos.

## Decisión

- El núcleo no lleva ningún programa. Monta el disco, arranca `/bin/shell` en `/home` y, si no puede, dice por qué y se apaga con un código de fallo.
- `crates/abi` y `crates/runtime` son la interfaz pública: lo que se acuerda con el núcleo y lo que necesita cualquier programa (arranque, llamadas, texto y guion de enlazado). Los programas de verdad viven en `rv64-userland` y dependen de los dos.
- Aquí se quedan `crates/test-programs`, los mínimos para probar cada cosa del núcleo sin depender de otro repositorio.
- Los ficheros se usan por su número, sin abrir ni cerrar nada: el núcleo no guarda nada por programa. Un número deja de valer cuando se borra su fichero, aunque el hueco se reutilice.

## Consecuencias

- El núcleo y el disco pueden no ser de la misma versión. Cambiar una llamada obliga a compilar los dos contra el mismo `abi`.
- Las rutas se resuelven en el núcleo sobre el texto, porque no hay enlaces que seguir.
- La salida de un programa es la terminal o el final de un fichero. No hay tuberías.
