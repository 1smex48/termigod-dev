# Las fuentes que vienen con la app

IBM Plex Sans, para la interfaz, y Lilex, para el terminal y el editor (`docs/identidad-visual.md`, punto 3 de «Decisiones (2026-12-18)»). Van con la app en archivos aparte, junto al ejecutable, y las carga `tg-ui` al arrancar (`src/fonts.rs`).

| Carpeta | De dónde sale | Archivo bajado el 2026-12-27, tamaño y SHA-256 | Qué se ha cogido | Versión que lleva dentro |
|---|---|---|---|---|
| `ibm-plex-sans/` | https://github.com/IBM/plex/releases, `@ibm/plex-sans@1.3.6` | `ibm-plex-sans.zip`, 10.159.915 bytes, `a52bd405930040a6bfdb5c8aff67f1b7205538999986e2186d8f8895ca6a5de1` | Cuatro de `fonts/complete/ttf/`, con su licencia | 3.006 |
| `lilex/` | https://github.com/mishamyrt/Lilex/releases, `2.630` | `Lilex.zip`, 3.973.299 bytes, `c946bf022f22895799eb69bcc5f2318ed4089e4e34b90054dfd78ed5316728e0` | Cuatro de `ttf/`. El `OFL.txt` es el del repositorio en esa etiqueta, porque el zip no lo trae | 2.630 |

- **La licencia** de las dos es la SIL Open Font License 1.1. El `OFL.txt` de cada una va siempre con sus archivos. «Plex» es un nombre reservado: una IBM Plex modificada no puede llamarse así.
- **No se modifican**: ni se recortan, ni se convierten, ni se corrige un final de línea: `.gitattributes` hace que git tampoco los toque.
- **`SHA256SUMS`** lleva el hash de cada archivo, como los escribe `sha256sum`. Con él, `tg-ui` no carga uno que no sea el suyo y `cargo xtask dist` no lo empaqueta. Se comprueba a mano con `sha256sum -c SHA256SUMS`, desde esta carpeta.

**Para cambiar de versión**: los archivos nuevos, `SHA256SUMS`, esta tabla, la de `docs/identidad-visual.md` y las versiones de `xtask/src/third_party.rs`. Los tests de `tg-ui` y de `xtask` fallan si no dicen lo mismo.
