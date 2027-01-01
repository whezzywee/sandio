#![windows_subsystem = "windows"]
mod accounts;
mod attachment;
mod backup;
mod banner;
mod files;
mod icons;
mod input;
mod lan;
mod media;
mod markup;
mod mesh;
pub mod peer;
pub use mesh::Mesh;
mod profile;
mod qr;
mod room;
mod rubylight;
mod scale;
mod screen;
mod sources;
mod spatial;
mod stream_audio;
mod trust;
mod ui;
mod updates;
mod voice;

use gpui::{prelude::*, *};
use std::{net::SocketAddrV4, path::PathBuf, time::Instant};

/// Optional overrides, mainly for running two copies on one PC:
/// `--home <dir>` keeps a separate identity and settings, `--port <n>` moves
/// discovery, and `--connect <ip:port>` dials a copy directly.
pub struct Args {
    /// Where all accounts of this PC are. `home` is the folder of the open one.
    pub root: PathBuf,
    pub home: PathBuf,
    pub port: u16,
    pub connect: Option<SocketAddrV4>,
    pub bench: bool,
}
fn args() -> Args {
    let mut a = Args {
        root: PathBuf::new(),
        home: directories::BaseDirs::new()
            .expect("Windows user profile")
            .data_local_dir()
            .join("Sandio"),
        port: lan::PORT,
        connect: None,
        bench: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--benchmark" => a.bench = true,
            "--home" => a.home = it.next().map(PathBuf::from).unwrap_or(a.home),
            "--port" => a.port = it.next().and_then(|p| p.parse().ok()).unwrap_or(a.port),
            "--connect" => a.connect = it.next().and_then(|p| p.parse().ok()),
            _ => {}
        }
    }
    a
}

actions!(sandio, [SendMessage, Back]);
fn main() {
    let start = Instant::now();
    std::panic::set_hook(Box::new(|info| {
        static FIRST: std::sync::Once = std::sync::Once::new();
        FIRST.call_once(|| {
            let _ = std::fs::write(
                std::env::temp_dir().join("sandio-panic.txt"),
                format!("{}\n{}", info, std::backtrace::Backtrace::force_capture()),
            );
        });
    }));
    let mut args = args();
    args.root = args.home.clone();
    let opened = accounts::open(&args.root).and_then(|home| {
        args.home = home;
        trust::finish_sign_out(&args.home)?;
        backup::finish(&args.home)
    });
    if let Err(e) = opened {
        trust::startup_error(e)
    }
    let bench = args.bench;
    gpui_platform::application().run(move |cx: &mut App| {
        cx.on_window_closed(|cx, _| {
            if !cx
                .windows()
                .iter()
                .any(|w| w.downcast::<ui::Room>().is_some())
            {
                cx.quit()
            }
        })
        .detach();
        cx.bind_keys([
            KeyBinding::new("enter", SendMessage, None),
            KeyBinding::new("escape", Back, None),
        ]);
        input::bind(cx);
        let bounds = Bounds::centered(None, size(px(1130.), px(742.)), cx);
        let opening = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(940.), px(630.))),
                inactive_frame_interval: None,
                titlebar: Some(TitlebarOptions {
                    title: Some("Sandio".into()),
                    appears_transparent: true,
                    ..Default::default()
                }),
                ..Default::default()
            },
            move |window, cx| {
                let app = cx.new(|cx| ui::Room::new(args, window, cx));
                cx.activate(true);
                app
            },
        );
        cx.spawn(async move |cx| {
            let _window = opening.await?;
            if bench {
                let elapsed = start.elapsed().as_secs_f64() * 1000.;
                let _ = std::fs::write("sandio-frame-ms.txt", format!("{elapsed:.3}"));
                cx.update(|cx| cx.quit());
            }
            anyhow::Ok(())
        })
        .detach_and_log_err(cx);
    });
}
