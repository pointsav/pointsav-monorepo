<!-- SPDX-License-Identifier: Apache-2.0 -->
<!-- SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc. -->
# tool-website-wiki-documentation

[Leer en español](README.es.md)

The site tool of the documentation wiki (https://documentation.pointsav.com). It is thin: the site's facts are one data file, `profile.tsv`, compiled into the binary, and everything else is `tool-website-core`. The crate carries no site-specific code (operator ruling 2026-12-28), so the projects and corporate wikis are copies that differ only in their profile.

```
tool-website-wiki-documentation profile
tool-website-wiki-documentation init --site DIR --date YYYY-MM-DD
tool-website-wiki-documentation verify --site DIR
tool-website-wiki-documentation <any tool-website-core command>
```

- `profile` prints the profile and writes nothing.
- `init` starts the site folder (`site.lock` and an empty `index.csv`, layout version 1) with the pack, release and tenant taken from the profile. The folder must be named `documentation`; a folder with another name, a bad date or an existing `site.lock` is refused and nothing is written.
- `verify` reads `site.lock` and lists every field that differs from the profile (site, pack, pack release, tenant, token release, index format). It writes nothing and exits 1 on any difference.
- Any other command (`pin`, `pins`, `site cut`, `site current`, `site check`, `tokens check`, `probe`, `capture`, ...) goes to `tool-website-core` unchanged. A person approves every `cut` and `current` with initials and a decision reference.

The profile holds: site, title, brand, tenant, pack, pack release, an optional token release, and the page kinds. No token release is recorded for this site, so none is written. Before the first `pin`, a person should compare the engine's `static/` with the pack (project-knowledge's request).

Nothing here is deployed, signs, or talks to a server.
