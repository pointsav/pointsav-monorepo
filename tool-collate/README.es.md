# tool-collate

El lector de páginas compartido. Recorre una carpeta de páginas Markdown, lee el frontmatter de cada página (opcional: correcto, ausente o inválido) y su estructura (títulos, enlaces, tablas, bloques de código) y presenta recuentos. Solo lectura; no escribe nada y no contiene reglas de ningún tipo de página en particular.

```
tool-collate scan <carpeta> [--keep <carpeta-oculta>]...
```

El informe contiene solo recuentos: páginas encontradas y leídas, archivos ilegibles, frontmatter correcto / ausente / inválido, enlaces relativos revisados y rotos, enlaces no revisados (un esquema, un `#ancla` o una ruta `/sitio/ruta`) y carpetas omitidas por regla. Las carpetas ocultas, `target`, `node_modules` y `vendor-*` se omiten salvo que `--keep` nombre la carpeta oculta.

Las herramientas para tipos concretos de página (wiki, investigación, agentes) dependen de este crate para la lectura y aportan sus propias reglas. El recorrido de carpetas es el `walk` compartido de `tool-precedent-core`. La única dependencia de terceros es `yaml-rust2` (con su función opcional de juegos de caracteres desactivada), porque un analizador escrito a mano interpreta mal el frontmatter real (listas anidadas, bloques literales, escapes). Sustituye a `serde_yaml`, que está obsoleto y envuelve un analizador en C portado a Rust inseguro. El código propio del crate es `#![forbid(unsafe_code)]`; `yaml-rust2` no tiene código `unsafe` en su propio fuente, pero cuatro crates pequeños de colecciones debajo (`arraydeque`, `hashlink`, `hashbrown`, `foldhash`) sí lo tienen. Según `cargo geiger`, el árbol de dependencias pasó de 226 funciones inseguras y 16.971 expresiones inseguras a 15 y 2.706. Se reduce, no llega a cero.

Las pruebas usan solo páginas inventadas en `tests/fixtures/pages`.

Licencia: Apache-2.0.

Cómo se lee una página (tras la auditoría del 2026-12-22):

- El frontmatter se cierra en la primera línea que es `---` con espacios finales opcionales. Esa línea puede seguir directamente a la de apertura (un bloque vacío, que se lee como correcto sin campos) o ser la última línea del archivo sin salto de línea.
- Una línea con `#` dentro de un bloque de código cercado no es un encabezado. Un enlace dentro de un bloque cercado o de un fragmento de código en línea (en una sola línea) no es un enlace.
- El destino de un enlace se lee como lo hace Markdown: `<...>`, paréntesis equilibrados, y se descarta un título tras un espacio. Debe cerrarse en la misma línea dentro de 2.048 bytes. Un `%20` y similares en un destino relativo se decodifica antes de buscar el archivo.
- Las posiciones de las tablas son posiciones reales en bytes con líneas LF o CRLF. La búsqueda de enlaces es lineal en el tamaño de la página.

Valores del frontmatter (cambio del 2026-12-23, al sustituir `serde_yaml`):

- `Frontmatter::get` devuelve ahora el `Value` propio de este crate (nulo, booleano, entero, decimal tal como se escribió, texto, lista, mapa) en lugar de un tipo de `serde_yaml`. `get_str`, `title`, `field_names` y `parse` no cambian. Nada fuera de este crate usaba `get`.
- Un bloque que no es un mapa, o que está vacío o solo tiene comentarios, se lee como correcto sin campos. Una clave que no es texto se omite. Un bloque con más de un documento YAML, una clave repetida o anidamiento de más de 64 niveles es inválido. Un alias se lee como el valor al que nombra.
- Diferencias conocidas respecto al lector anterior, halladas ejecutando ambos sobre 20.056 bloques (50 escritos a mano): un tabulador justo después de `:` (`clave:<TAB>valor`) ahora es inválido, aunque YAML lo permite; un valor entre comillas que continúa en una línea que empieza en la columna 0 ahora es inválido, como exigen las reglas de YAML; un tabulador inicial suelto o una clave vacía (`: x`) ahora se acepta; `Null` y `0b11` se leen como texto; un bloque literal al final del bloque conserva su salto de línea final. Unos 5 de cada 100 bloques del conjunto de prueba generado, en parte roto, difieren en algo; la mayoría de las diferencias están en texto que no es YAML razonable.
- No se hizo: el lector anterior no se conserva como alternativa y no se repara un tabulador tras los dos puntos.
- Comprobado en páginas reales: `scan` con el lector antiguo y el nuevo sobre los cinco repositorios públicos de contenido de la wiki (1.188 páginas: documentación 596, proyectos 382, corporativo 178, las dos revistas 32) dio informes idénticos (frontmatter correcto, ausente y malo, y los conteos de enlaces). La diferencia con un tabulador tras los dos puntos no apareció en ellas.
