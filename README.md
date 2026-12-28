# Termigod

**En desarrollo. No está listo para usarse.** No hay ninguna versión publicada, y cualquier cosa puede cambiar o dejar de funcionar. Por ahora no se aceptan incidencias ni contribuciones.

Es una app de escritorio en Rust que quiere juntar un terminal y un IDE para trabajar con agentes de código. Hoy abre terminales y lleva varias sesiones de agentes a la vez, cada una en su copia del proyecto y su rama. Todavía no hay editor, y con agentes de verdad se ha probado solo que arrancan. Se prueba sobre todo en Windows.

## Documentos

- [docs/plan.md](docs/plan.md): el plan.
- [docs/decisions/](docs/decisions/): las decisiones tomadas, con lo que se midió.
- [AGENTS.md](AGENTS.md): las reglas para cambiar código.

El repositorio empieza sin historial. Los planes y las notas citan commits, pull requests, ejecuciones de Actions y archivos de antes que no están en esta copia, como `docs/research/`, `docs/pendiente-hito-0.md`, la nota 0006, los datos en bruto de las medidas y casi todo `spikes/`.

## Compilar

Hace falta [rustup](https://rustup.rs); la versión de Rust la fija `rust-toolchain.toml`.

| Sistema | Antes de compilar |
|---|---|
| Windows x64, build 10.0.26100 o posterior | Las Build Tools de MSVC con el SDK de Windows, PowerShell 7 en el `PATH`, y `cargo xtask fetch-native` |
| Linux x86_64 | En Ubuntu, `libfontconfig-dev`, `libwayland-dev`, `libx11-xcb-dev` y `libxkbcommon-x11-dev`; y `cargo xtask build-ghostty` |
| macOS arm64 | `cargo xtask build-ghostty` |

```
cargo build --package tg-app --release
```

El ejecutable queda en `target/release/`, con el nombre `termigod`. En Linux y en macOS solo se han pasado los tests: nadie ha abierto la ventana.

Las comprobaciones son `cargo xtask check`, que necesita cargo-nextest 0.9.154, cargo-deny 0.22.3 y, en Windows, Git para Windows; si falta algo, dice cómo se instala.

## Licencia

Copyright (C) 2026 los autores de Termigod.

Termigod es software libre: puedes redistribuirlo y modificarlo bajo los términos de la Licencia Pública General de GNU publicada por la Free Software Foundation, en su versión 3 o, si lo prefieres, en cualquier versión posterior (GPL-3.0-or-later). Se distribuye sin ninguna garantía. El texto completo está en [LICENSE](LICENSE).

Las fuentes IBM Plex Sans y Lilex, en `crates/ui/tg-ui/assets/fonts/`, son de sus autores y van con la SIL Open Font License 1.1, cada una con su `OFL.txt`.
