# 0006 — Una conexión es de su programa, y las llamadas de red esperan

**Estado:** aceptada (2026-12-24)

## Contexto

La pila TCP/IP ([tcpip-stack](https://github.com/juanmmm21/tcpip-stack)) nunca espera: contesta que aún no se puede. Un programa no debería tener que preguntar en bucle. Y un ordenador de la red puede desaparecer sin avisar, igual que un programa puede acabar a medias.

## Decisión

- Las llamadas de red esperan igual que las demás: se apunta a qué, y la llamada se repite cuando ya se puede cumplir ([0001](0001-un-programa-es-una-llamada.md)). No hay modo sin esperas.
- Para atender al teclado y a la red a la vez hay una sola llamada, `wait_input`, que dice cuál de los dos tiene algo.
- Cada conexión es del programa que la abrió. Los demás no pueden usarla ni adivinando su número, y se cierra sola cuando termina, sea como sea. Con los ficheros no hace falta ([0005](0005-los-programas-vienen-del-disco.md)), pero aquí hay alguien esperando al otro lado.
- La tarjeta avisa con una interrupción cuando llega una trama. Lo que manda un programa sale en su propia llamada, sin esperar a que se le acabe el turno.
- La dirección y las conexiones se dejan en la memoria, en un formato fijo, como la lista de procesos ([0003](0003-la-lista-de-procesos-a-la-vista.md)).
- Sin tarjeta de red, todo lo demás funciona, y esas llamadas dicen que no hay.

## Consecuencias

- Un programa que atiende a varios a la vez no se puede escribir: atiende a uno detrás de otro, y los demás esperan su turno en el puerto.
- Un hijo no hereda las conexiones de su padre.
- Lo común de los dispositivos virtio está en `virtio.rs`: un tercero solo pone lo suyo.
- La pila del núcleo crece a 128 KiB, porque una conexión mide 17 y se monta en ella.
