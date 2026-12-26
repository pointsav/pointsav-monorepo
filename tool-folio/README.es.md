# tool-folio

Una familia de motores de renderizado propios, en Rust nativo y sin crates de terceros. Quien llama construye un documento tipado (la IR) y tool-folio escribe los bytes: PDF, DOCX, HTML, XLSX y CSV. Sustituye a `tool-typeset` de forma gradual.

## Estado

Funcional; todos los crates están en la versión 0.1.0. Antes de la 1.0 pueden darse cambios incompatibles en la IR, que se listan en `assurance/REQUIREMENTS.md`.

| Salida | Crate | Estado |
|---|---|---|
| PDF | `tool-folio-pdf` | Etiquetado, estructura PDF/A, tipografía serif Tinos incrustada, compresión determinista, imágenes, recuadros de párrafo, encabezados y pies de página, portadas y enlaces (una referencia de página es un enlace interno a su ancla); unión de archivos PDF escritos por tool-folio; una carpeta (binder) de esos archivos con hojas separadoras, un botón INDEX en cada página de sección, un índice de marcadores de la carpeta y ajustes del visor |
| DOCX | `tool-folio-docx` | Estilos, tablas, encabezados y pies, imágenes, márgenes por sección |
| HTML | `tool-folio-html` | Salida con tema y notas de pérdida |
| XLSX | `tool-folio-xlsx` | Libros con estilos y fórmulas; hojas ocultas; recálculo opcional al abrir |
| CSV | `tool-folio-csv` | Tablas |
| Verificación de fórmulas | `tool-folio-calc` | Evaluador decimal exacto y verificador de valores en caché para fórmulas de hojas |

El crate de fachada de la raíz (`src/lib.rs`) es `render(&Document, Target) -> Result<Artifact>` sobre los cinco crates de salida (una sola dependencia; los crates de salida pueden seguir usándose directamente). Está en canonical desde el lote 4 (`4c512840a3`); `CONSUMING.md` da la receta de copia fijada sin conexión. Aún no están disponibles: una tipografía sans incrustada, gráficos y la lectura de PDF que tool-folio no haya escrito. Word no ha estado disponible para verificar la salida DOCX; LibreOffice y python-docx la abren. No se han ejecutado validadores de PDF/A ni de PDF/UA.

## Uso

Lea `CONSUMING.md`: puntos de entrada admitidos, qué crates son internos, cómo fijar un commit canónico, versiones, migración desde `tool-typeset` y cómo enviar solicitudes.

## Estructura

Un espacio de trabajo anidado e independiente, excluido del espacio de trabajo del monorepo como `service-slm`. El código está en `crates/`; los registros de requisitos, trazabilidad y verificación están en `assurance/`; `compat/typeset` convierte un documento de `tool-typeset` a la IR; `xtask` ejecuta las verificaciones del proyecto (`cargo xtask all`).

## Licencia

Apache-2.0. Las fuentes Tinos incluidas son Apache-2.0; la procedencia y el texto de la licencia están en `crates/fonts-tinos/`.
