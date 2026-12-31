<!-- SPDX-License-Identifier: Apache-2.0 -->
<!-- SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc. -->
# tool-website-newsroom-pointsav

[Leer en español](README.es.md)

The site tool of the pointsav newsroom. It is thin: the site's facts are one data file, `profile.tsv`, compiled into the binary, and everything else is `tool-website-core`. The crate carries no site-specific code (operator ruling 2026-12-28), so the site tools are copies that differ only in their profile.

```
tool-website-newsroom-pointsav profile
tool-website-newsroom-pointsav init --site DIR --date YYYY-MM-DD
tool-website-newsroom-pointsav verify --site DIR
tool-website-newsroom-pointsav <any tool-website-core command>
```

- `profile` prints the profile and writes nothing.
- `init` starts the site folder (`site.lock` and an empty `index.csv`, layout version 1) with the tenant taken from the profile (and the pack and release, when it has them). The folder must be named `newsroom-pointsav`; a folder with another name, a bad date or an existing `site.lock` is refused and nothing is written.
- `verify` reads `site.lock` and lists every field that differs from the profile (site, pack, pack release, tenant, token release, index format). It writes nothing and exits 1 on any difference.
- Any other command (`pin`, `pins`, `site cut`, `site current`, `site check`, `tokens check`, `probe`, `capture`, ...) goes to `tool-website-core` unchanged. A person approves every `cut` and `current` with initials and a decision reference.

The profile holds: site, title, brand, tenant, an optional pack and pack release (both or neither), an optional token release, and the page kinds. Nothing is built for this newsroom yet, so it has no pack and no token release. The title, the tenant and the two kinds (`feed`, `release`) are the operator's choice of 2026-12-30 and change in this one file.

Nothing here is deployed, signs, or talks to a server.
