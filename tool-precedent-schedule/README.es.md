# tool-precedent-schedule

El miembro de programación de la familia `tool-precedent-*`. Método de la ruta crítica (CPM) sobre una lista de tareas: para cada tarea da el inicio y el fin tempranos y tardíos, la holgura y si la tarea es crítica. Cálculo puro: sin archivos, sin red, sin reloj. Las unidades son desplazamientos en días que elige quien llama, nunca fechas reales. Los vínculos son solo de fin a inicio; no hay calendarios ni recursos.

Se movió desde el módulo `cpm` de `service-schedule`, de modo que el panel de Cronograma de Workbench, el demonio de cronograma y el planificador comparten una sola implementación. El cálculo es el mismo que antes para toda entrada válida.

## Qué hace

- `compute(&[Task]) -> Result<Vec<ComputedTask>, CpmError>`. Las tareas salen en orden de dependencia; las que quedan listas a la vez salen en orden de identificador, sea cual sea el orden en que se dieron.
- Rechaza, con un error con nombre, lo que daría un cronograma equivocado: un identificador de tarea usado dos veces, una duración que no sea un número finito de días de al menos cero (NaN, infinita, negativa), una dependencia desconocida, un ciclo (una tarea que depende de sí misma lo es) y duraciones que suman más del mayor número que cabe en un decimal.
- `no_std` con `alloc`: compílese con `--no-default-features` para un dominio de protección sin sistema operativo. La característica `serde` añade JSON para el demonio. Cero dependencias de terceros por defecto.

## Reglas que sigue

- `#![forbid(unsafe_code)]`. La biblioteca no usa `unwrap`, `expect`, `panic` ni índices de segmento; la tabla de lints de `Cargo.toml` los deniega, junto con clippy pedantic, y las pruebas sí pueden usarlos.
- Cadena de herramientas fijada en 1.96.1 (regla 11 del Perfil Rust de Foundry).
- Las dependencias se resuelven a posiciones una sola vez, antes de calcular cualquier fecha, de modo que ningún paso posterior busca un nombre.

## Cambios en esta versión

`CpmError` ahora es `#[non_exhaustive]` y tiene tres tipos nuevos (`DuplicateTask`, `BadDuration`, `Overflow`). El código que comparaba los dos tipos antiguos sin un brazo final necesita uno. Para una entrada válida la salida es la de la versión anterior (comprobado contra ella en 3 000 grafos de tareas aleatorios).

Apache-2.0. Responsable: project-precedent.
