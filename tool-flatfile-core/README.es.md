# tool-flatfile-core

La base sin dependencias de las herramientas de archivos planos. Contiene lo que toda herramienta de archivos planos necesita y nada más: el tipo de error, un lector y escritor CSV estricto, rangos y ediciones, el árbol de archivos con sus comprobaciones de confinamiento, el recorrido, un SHA-256 solo con la biblioteca estándar, y el límite de tamaño y la comprobación UTF-8 que comparten los puntos de entrada de los decodificadores.

Se movió sin cambiar un solo byte desde `tool-precedent-core` (`error`, `csv`, `span`, `tree`, `walk`) y `tool-precedent-code` (`sha256`). `tool-precedent-core` reexporta los módulos movidos, de modo que todas las rutas existentes siguen funcionando. Solo `fuzz.rs` es nuevo: la parte genérica del módulo fuzz del núcleo (`MAX_INPUT_BYTES`, `text`, `text_capped`, `csv`).

Estado: el movimiento fue el primer cambio; el segundo llevó el crate al Perfil Rust de Foundry (tabla de lints, clippy pedantic sin unwrap, expect, panic ni indexación fuera de las pruebas, los cuatro vectores NIST de SHA-256). El comportamiento no cambia: la línea base CLI y todas las pruebas son idénticas.

Sin dependencias. Apache-2.0.
