<!-- SPDX-License-Identifier: Apache-2.0 -->
<!-- SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc. -->
# tool-website-gis-woodfine

[Read in English](README.md)

La herramienta de sitio del sitio GIS de woodfine (gis.woodfinegroup.com). Es delgada: los datos del sitio son un solo archivo, `profile.tsv`, compilado en el binario, y todo lo demás es `tool-website-core`. El crate no lleva código propio de ningún sitio (decisión del operador, 2026-12-28), así que las herramientas de sitio son copias que solo difieren en su perfil.

```
tool-website-gis-woodfine profile
tool-website-gis-woodfine init --site DIR --date AAAA-MM-DD
tool-website-gis-woodfine verify --site DIR
tool-website-gis-woodfine <cualquier comando de tool-website-core>
```

- `profile` muestra el perfil y no escribe nada.
- `init` crea la carpeta del sitio (`site.lock` y un `index.csv` vacío, disposición versión 1) con el inquilino tomado del perfil (y el pack y la versión, si los tiene). La carpeta debe llamarse `gis-woodfine`; una carpeta con otro nombre, una fecha mala o un `site.lock` existente se rechaza y no se escribe nada.
- `verify` lee `site.lock` y lista cada campo que difiere del perfil (sitio, pack, versión del pack, inquilino, versión de tokens, formato del índice). No escribe nada y sale con 1 si hay alguna diferencia.
- Cualquier otro comando (`pin`, `pins`, `site cut`, `site current`, `site check`, `tokens check`, `probe`, `capture`, ...) pasa a `tool-website-core` sin cambios. Una persona aprueba cada `cut` y `current` con sus iniciales y una referencia de decisión.

El perfil contiene: sitio, título, marca, inquilino, un pack y su versión opcionales (ambos o ninguno), una versión de tokens opcional y los tipos de página. La envoltura del sitio GIS es HTML escrito a mano (sin pack) y el sitio no tiene `tokens.css` (sin versión de tokens), así que ninguno de los dos se indica. El título y el inquilino son los valores propios de project-gis del 2026-12-31; los cuatro tipos (`map`, `research`, `working-paper`, `working-paper-index`) son la elección del operador del mismo día y cambian en este único archivo.

Nada de esto está desplegado, firma ni habla con un servidor.
