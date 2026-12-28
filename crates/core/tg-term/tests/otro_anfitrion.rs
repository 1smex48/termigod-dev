//! El trait [`TerminalHost`](tg_term::TerminalHost) se puede cumplir desde otro
//! crate: es lo que hará el cliente del hito 4, y lo que puede hacer un test de
//! quien usa los terminales.

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use serde::Serialize;
    use serde::de::DeserializeOwned;
    use tg_pty::{ClosePolicy, CommandSpec, GlyphWidth, SpawnSpec};
    use tg_term::{
        Error, HiddenQueries, OpenSpec, PasteId, Pasted, ProgramExit, Result, Since, Submitted,
        TermUpdate, TerminalHost, Theme, TypedSince, Updates,
    };
    use tg_types::{GridSize, TerminalId};
    use tg_vt::{
        CellPixels, ColorScheme, Frame, InputConfig, InputEvent, LineRange, Palette, Rgb, Scroll,
        TermEvent, TerminalColors, TerminalOptions, TextSpan,
    };

    /// Un anfitrión sin ningún terminal dentro. Todo lo que entra y sale de él pasa
    /// por JSON, como si estuviera en otro proceso.
    struct Client;

    /// Las que quedan por dar.
    struct ClientUpdates(VecDeque<TermUpdate>);

    /// Lo manda al otro lado, y da lo que llega.
    fn send<T: Serialize + DeserializeOwned>(value: &T) -> T {
        serde_json::from_str(&serde_json::to_string(value).unwrap()).unwrap()
    }

    impl Updates for ClientUpdates {
        async fn next(&mut self) -> Option<TermUpdate> {
            self.0.pop_front().as_ref().map(send)
        }
    }

    impl TerminalHost for Client {
        type Updates = ClientUpdates;

        async fn open(&self, spec: OpenSpec) -> Result<TerminalId> {
            Ok(TerminalId::new(send(&spec).spawn.size.cols().into()))
        }

        async fn attach(&self, id: TerminalId) -> Result<(Frame, ClientUpdates)> {
            let screen = Frame::blank(send(&size()));
            let changed = TermUpdate {
                frame: Some(Frame {
                    title: format!("soy {}", send(&id)),
                    ..screen.clone()
                }),
                ..TermUpdate::default()
            };
            let last = TermUpdate {
                exit: Some(ProgramExit::Code(3)),
                ended: true,
                ..TermUpdate::default()
            };
            Ok((send(&screen), ClientUpdates([changed, last].into())))
        }

        async fn listen(&self, id: TerminalId) -> Result<ClientUpdates> {
            let rang = TermUpdate {
                events: vec![TermEvent::Bell; send(&id).get() as usize],
                ..TermUpdate::default()
            };
            let last = TermUpdate {
                ended: true,
                ..TermUpdate::default()
            };
            Ok(ClientUpdates([rang, last].into()))
        }

        async fn input(&self, id: TerminalId, event: InputEvent) -> Result<()> {
            let InputEvent::Paste(text) = send(&event) else {
                return Ok(());
            };
            Err(send(&Error::closed(format!("escribir en {id}"), text)))
        }

        async fn paste_framed(
            &self,
            id: TerminalId,
            parts: Vec<String>,
            sign: String,
        ) -> Result<Pasted> {
            let (parts, sign) = send(&(parts, sign));
            Ok(send(&Pasted::Done {
                paste: PasteId::new(id.get() + parts.len() as u64),
                typed_before: sign.is_empty(),
            }))
        }

        async fn since(&self, id: TerminalId, paste: PasteId) -> Result<Since> {
            Ok(send(&Since {
                seen: send(&paste).get() > id.get(),
                typed: TypedSince::Nothing,
            }))
        }

        async fn submit(&self, id: TerminalId, paste: PasteId) -> Result<Submitted> {
            let is_seen = self.since(id, paste).await?.seen;
            Ok(send(&if is_seen {
                Submitted::Pressed
            } else {
                Submitted::NotSeen
            }))
        }

        async fn mark_typed(&self, _: TerminalId) -> Result<()> {
            Ok(())
        }

        async fn scroll(&self, _: TerminalId, to: Scroll) -> Result<()> {
            send(&to);
            Ok(())
        }

        async fn resize(&self, _: TerminalId, size: GridSize, cell_px: CellPixels) -> Result<()> {
            send(&(size, cell_px));
            Ok(())
        }

        async fn set_theme(&self, theme: Theme) -> Result<()> {
            send(&theme);
            Ok(())
        }

        async fn scrollback_text(&self, _: TerminalId, range: LineRange) -> Result<String> {
            Ok(format!("{:?}", send(&range)))
        }

        async fn text(&self, _: TerminalId, span: TextSpan) -> Result<String> {
            Ok(format!("{:?}", send(&span)))
        }

        async fn close(&self, _: TerminalId) -> Result<()> {
            Ok(())
        }
    }

    fn size() -> GridSize {
        GridSize::new(20, 5).unwrap()
    }

    fn spec() -> OpenSpec {
        let gray = Rgb::new(7, 7, 7);
        OpenSpec {
            spawn: SpawnSpec {
                command: CommandSpec::Args {
                    program: "programa".into(),
                    args: Vec::new(),
                },
                cwd: "carpeta".into(),
                env: Vec::new(),
                size: size(),
                glyph_width: GlyphWidth::Grapheme,
                on_close: ClosePolicy::KillTree,
            },
            cell_px: CellPixels::new(8, 16).unwrap(),
            options: TerminalOptions {
                scrollback_lines: 0,
                scrollback_max_bytes: None,
                grapheme_clustering: true,
                resize_pulls_scrollback: false,
                kitty_image_storage_limit: 0,
            },
            input: InputConfig::ALL,
            theme: Theme {
                scheme: ColorScheme::Dark,
                colors: TerminalColors {
                    foreground: gray,
                    background: gray,
                    cursor: gray,
                    palette: Palette::xterm([gray; 16]),
                },
            },
            record_to: Some("grabaciones".into()),
            hidden_queries: HiddenQueries::default(),
        }
    }

    /// Como lo usará `tg-core`: sin saber qué anfitrión es, y mirando cada terminal
    /// en su tarea. Da la última pantalla y cómo acabó el programa.
    async fn watch<H: TerminalHost>(host: &H) -> (Frame, Option<ProgramExit>) {
        let id = host.open(spec()).await.unwrap();
        let (mut screen, mut updates) = host.attach(id).await.unwrap();
        let watcher = tokio::spawn(async move {
            let mut exit = None;
            while let Some(update) = updates.next().await {
                if let Some(frame) = update.frame {
                    screen.apply(frame).unwrap();
                }
                exit = update.exit;
            }
            (screen, exit)
        });
        let event = InputEvent::Paste("no".to_owned());
        let error = host.input(id, event).await.unwrap_err();
        assert_eq!((error.detail(), error.is_closed()), ("no", true));
        host.scroll(id, Scroll::By(-3)).await.unwrap();
        host.mark_typed(id).await.unwrap();
        let parts = vec!["uno".to_owned(), "dos".to_owned()];
        let pasted = host.paste_framed(id, parts, "señal".to_owned()).await;
        let Pasted::Done {
            paste,
            typed_before: false,
        } = pasted.unwrap()
        else {
            panic!("no se ha pegado");
        };
        assert!(host.since(id, paste).await.unwrap().seen);
        let submitted = host.submit(id, paste).await.unwrap();
        assert_eq!(submitted, Submitted::Pressed);
        watcher.await.unwrap()
    }

    /// Lo mismo con uno que no se ve. Da cuántos eventos ha habido.
    async fn listen<H: TerminalHost>(host: &H) -> usize {
        let id = host.open(spec()).await.unwrap();
        let mut updates = host.listen(id).await.unwrap();
        let listener = tokio::spawn(async move {
            let mut events = 0;
            while let Some(update) = updates.next().await {
                assert_eq!(update.frame, None);
                events += update.events.len();
            }
            events
        });
        listener.await.unwrap()
    }

    #[test]
    fn el_trait_se_puede_cumplir_desde_otro_crate() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        assert_eq!(runtime.block_on(listen(&Client)), 20);
        let (screen, exit) = runtime.block_on(watch(&Client));
        assert_eq!(screen.title, "soy term-20");
        assert_eq!(exit, Some(ProgramExit::Code(3)));
    }
}
