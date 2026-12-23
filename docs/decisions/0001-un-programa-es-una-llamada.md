# 0001 — Para el núcleo, ejecutar un programa es llamar a una función

**Estado:** aceptada (2026-12-23)

## Contexto

Lo habitual es que cada programa tenga su propia pila dentro del núcleo, y que el núcleo salte de una a otra cuando un programa espera algo. Eso obliga a guardar también el estado del núcleo a medias y a proteger casi todo con cerrojos.

## Decisión

- Una sola pila del núcleo. `enter_user` baja a modo usuario y **vuelve** cuando el programa pide algo, falla o le interrumpen, con el motivo como resultado.
- El núcleo corre siempre con las interrupciones apagadas. Un trap suyo es un fallo, sin excepciones.
- El núcleo tiene su propia tabla de páginas y solo activa la de un programa mientras este corre. Las dos llevan el núcleo en el mismo sitio, para que los traps tengan dónde aterrizar.

## Consecuencias

- Repartir el procesador es un bucle de Rust que elige a quién llamar, y el estado de un programa parado son sus registros y su memoria, nada más.
- Quien mire desde fuera sabe quién corre leyendo `satp`.
- Una llamada que tenga que esperar no puede quedarse a medias dentro del núcleo: deja anotado qué espera el programa y se vuelve a intentar.
- Vale para un solo hart, que es lo que tiene la máquina.
