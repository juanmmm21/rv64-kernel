# 0004 — El núcleo espera al disco sin soltar el procesador

**Estado:** aceptada (2026-12-23)

## Contexto

Un disco virtio avisa con una interrupción cuando termina. Lo habitual es dormir al programa que lo pidió y dar el turno a otro. Pero el núcleo tiene una sola pila y no puede dejar una llamada a medias ([0001](0001-un-programa-es-una-llamada.md)), y una escritura en el sistema de ficheros son muchas peticiones seguidas que nadie puede partir.

## Decisión

- El driver hace una petición, mira la memoria hasta que el disco contesta y sigue. Las interrupciones del disco se quedan apagadas.
- Cada llamada que toca ficheros termina entera antes de que corra otro programa.
- El driver exige que el disco sepa vaciar su caché. Sin eso el diario no protege de nada, y es mejor no arrancar que prometerlo.

## Consecuencias

- El sistema de ficheros no necesita cerrojos: nunca hay dos operaciones a la vez.
- Mientras el disco trabaja no corre nadie más. En `rv64-machine` contesta en el acto y en QEMU tarda microsegundos; con un disco lento de verdad habría que cambiarlo.
