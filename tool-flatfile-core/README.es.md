# tool-flatfile-core

La base sin dependencias de las herramientas de archivos planos. Contiene lo que toda herramienta de archivos planos necesita y nada más: el tipo de error, un lector y escritor CSV estricto, rangos y ediciones, el árbol de archivos con sus comprobaciones de confinamiento, el recorrido, un SHA-256 solo con la biblioteca estándar, y el límite de tamaño y la comprobación UTF-8 que comparten los puntos de entrada de los decodificadores.

Se movió sin cambiar un solo byte desde `tool-precedent-core` (`error`, `csv`, `span`, `tree`, `walk`) y `tool-precedent-code` (`sha256`). `tool-precedent-core` reexporta los módulos movidos, de modo que todas las rutas existentes siguen funcionando. Solo `fuzz.rs` es nuevo: la parte genérica del módulo fuzz del núcleo (`MAX_INPUT_BYTES`, `text`, `text_capped`, `csv`).

Estado: el movimiento fue el primer cambio; el segundo llevó el crate al Perfil Rust de Foundry (tabla de lints, clippy pedantic sin unwrap, expect, panic ni indexación fuera de las pruebas, los cuatro vectores NIST de SHA-256). El comportamiento no cambia: la línea base CLI y todas las pruebas son idénticas.

Cambio tras la auditoría del 2026-12-22: `Root::write_atomic` usa ahora el mismo escritor que `csv::write_file_atomic`. Una reescritura conserva los permisos del archivo (antes, un archivo con modo 600 volvía con 664) y el contenido nuevo se sincroniza al disco antes del renombrado. La comprobación del sello protege contra una lectura cambiada; no es un cerrojo.

Sin dependencias. Apache-2.0.

## Fuzzing

`fuzz/` es un crate `cargo-fuzz` independiente con su propio `[workspace]`; no forma parte del workspace raíz. Requiere un toolchain nightly y `cargo install cargo-fuzz`. Se ejecuta desde esta carpeta:

```
cd fuzz
cargo +nightly fuzz run csv_reader -- -max_total_time=120 -max_len=4096
```

Objetivos: `csv_reader` (el análisis CSV estricto sobre cualquier byte), `text_cap` (el límite de tamaño y la comprobación UTF-8 con un límite derivado), `sha256` (comparado con un SHA-256 simple y aparte escrito en el objetivo), `span_edit` (validación de rangos, `apply_edit` y `remap_span` con valores cercanos a `usize::MAX`), `tree_resolve` (`Root::resolve` con rutas relativas aleatorias en un árbol temporal con enlaces simbólicos internos, externos y colgantes; la ruta resuelta debe quedar dentro de la raíz).

Qué se ejecutó (2026-12-23): cada objetivo una vez durante 120 segundos, con nightly, sin fallos. Es una prueba de humo; no demuestra la ausencia de fallos. No hubo ejecución larga, ni otro sanitizador que el de libFuzzer por defecto (AddressSanitizer), ni corpus conservado entre ejecuciones. `tree_resolve` deja una carpeta `flatfile-fuzz-resolve-<pid>` en el directorio temporal por proceso.
