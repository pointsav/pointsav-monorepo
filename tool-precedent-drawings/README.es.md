# tool-precedent-drawings

El miembro de captura de planos de la familia `tool-precedent-*`. Recorre una raíz de datos que quien lo llama indica en tiempo de ejecución, agrupa los archivos de planos que encuentra y escribe una fila de catálogo por grupo. Para los archivos `.ifc` también cuenta los tipos de entidad (por ejemplo muros y puertas) a partir del propio archivo, de modo que una fila dice qué contiene un plano sin adivinarlo por su nombre.

Fase 0. Lo que existe: el recorrido del catálogo y un contador de entidades IFC (ISO 10303-21). Aún no está construido: traer archivos desde FreeCAD ni el historial de versiones del Registro de Dibujos para planos.

## Qué hace

- Recorre `inputs/` y `outputs/` bajo la raíz de datos. Lee archivos `.ifc` y `.fcstd`, los agrupa por su nombre sin el sufijo de versión (`_JW`, `_MW`, `_V`, `_rev`) y adivina una categoría a partir del nombre (KeyPlan, Tile, FloorPlate, SitePlan, Elevation, Section, Detail).
- Cada fila contiene el plano, su categoría, cuántos archivos hay en el grupo, un archivo de muestra (el primer camino en orden de bytes, de modo que los mismos archivos dan el mismo catálogo en cada ejecución), los conteos de entidades IFC de esa muestra y una nota que dice por qué los conteos están vacíos cuando la muestra no se pudo abrir, leer o analizar. El archivo IFC se lee por bloques con una memoria pequeña y fija, y un `;` o `/*` dentro de una cadena no divide una sentencia ni abre un comentario. Los archivos nativos `.fcstd` se cuentan pero no se abren.
- Sin dependencias salvo `tool-precedent-core`, que aporta el código CSV.

## Comando

`tool-precedent-drawings catalog [--root DIR] [--out ARCHIVO]`. `--root` nunca toma por defecto una ruta de business-admin: quien lo llama indica la raíz de datos real. `--out` se rechaza si cae dentro de un repositorio git con remoto, para que los nombres y conteos reales de planos no lleguen a GitHub por accidente. Antes resuelve los enlaces simbólicos, sigue el archivo `.git` de un worktree o submódulo hasta su configuración, y rechaza cuando no puede saberlo (configuración ilegible, archivo `.git` que apunta a nada, configuración que incluye otro archivo). Un repositorio sin remoto se permite.

## Reglas que sigue

- Código en ingeniería, datos en su lugar: ninguna ruta a una carpeta de datos va incorporada al programa.
- Solo lectura sobre la raíz de datos. Nunca escribe allí.
- Solo conteos y nombres; no copia un plano.

Apache-2.0. Responsable: project-precedent.

El crate prohíbe el código unsafe (`#![forbid(unsafe_code)]` en `lib.rs` y `main.rs`); no tenía ninguno.
