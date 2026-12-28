<!-- SPDX-License-Identifier: Apache-2.0 -->
<!-- SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc. -->
# tool-website-wiki-documentation

[Read in English](README.md)

La herramienta de sitio de la wiki de documentación (https://documentation.pointsav.com). Es delgada: los datos del sitio son un solo archivo, `profile.tsv`, compilado en el binario, y todo lo demás es `tool-website-core`. El crate no lleva código propio de ningún sitio (decisión del operador, 2026-12-28), así que las wikis de proyectos y corporativa son copias que solo difieren en su perfil.

```
tool-website-wiki-documentation profile
tool-website-wiki-documentation init --site DIR --date AAAA-MM-DD
tool-website-wiki-documentation verify --site DIR
tool-website-wiki-documentation <cualquier comando de tool-website-core>
```

- `profile` muestra el perfil y no escribe nada.
- `init` crea la carpeta del sitio (`site.lock` y un `index.csv` vacío, disposición versión 1) con el pack, la versión y el inquilino tomados del perfil. La carpeta debe llamarse `documentation`; una carpeta con otro nombre, una fecha mala o un `site.lock` existente se rechaza y no se escribe nada.
- `verify` lee `site.lock` y lista cada campo que difiere del perfil (sitio, pack, versión del pack, inquilino, versión de tokens, formato del índice). No escribe nada y sale con 1 si hay alguna diferencia.
- Cualquier otro comando (`pin`, `pins`, `site cut`, `site current`, `site check`, `tokens check`, `probe`, `capture`, ...) pasa a `tool-website-core` sin cambios. Una persona aprueba cada `cut` y `current` con sus iniciales y una referencia de decisión.

El perfil contiene: sitio, título, marca, inquilino, pack, versión del pack, una versión de tokens opcional y los tipos de página. Para este sitio no hay versión de tokens registrada, así que no se escribe ninguna. Antes del primer `pin`, una persona debe comparar el `static/` del motor con el pack (petición de project-knowledge).

Nada de esto está desplegado, firma ni habla con un servidor.
