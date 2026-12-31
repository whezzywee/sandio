// The desktop package only builds a binary. Keep the same module hierarchy here.
#[path = "../src"]
#[allow(dead_code)]
mod desktop {
    pub mod attachment;
    pub mod files;
    pub mod lan;
    pub mod media;
    pub mod mesh;
    pub mod peer;
    pub mod profile;
    pub mod room;
    pub mod rubylight;
    pub mod screen;
    pub mod sources;
    pub mod spatial;
    pub mod stream_audio;
    pub mod trust;
    pub mod updates;
    pub mod voice;
}
use desktop::*;
use mesh::Mesh;
use peer::Event;
use room::Room;
use std::{
    io::{BufRead, BufReader},
    os::windows::process::CommandExt,
    process::{Child, Command, Stdio},
    sync::{Arc, mpsc},
    thread,
    time::{Duration, Instant},
};

const TIMEOUT: Duration = Duration::from_secs(30);

struct Testnet(Child);

impl Testnet {
    fn start() -> (Self, u16) {
        let mut net = Self(
            Command::new("node")
                .args([
                    "-e",
                    r#"
                    require('./peer/node_modules/hyperdht/testnet')(3).then(net => {
                      console.log(net.bootstrap[0].port)
                      process.stdin.on('end', () => net.destroy()).resume()
                    })
                    "#,
                ])
                .creation_flags(0x08000000)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap(),
        );
        let stdout = net.0.stdout.take().unwrap();
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let mut line = String::new();
            if BufReader::new(stdout).read_line(&mut line).is_ok() {
                let _ = tx.send(line);
            }
        });
        let port = rx.recv_timeout(TIMEOUT).unwrap().trim().parse().unwrap();
        (net, port)
    }
}

impl Drop for Testnet {
    fn drop(&mut self) {
        drop(self.0.stdin.take());
        for _ in 0..100 {
            if let Ok(Some(_)) = self.0.try_wait() {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn until(label: &str, mut ready: impl FnMut() -> bool) {
    let start = Instant::now();
    while !ready() {
        assert!(start.elapsed() < TIMEOUT, "Timed out waiting for {label}");
        thread::sleep(Duration::from_millis(10));
    }
}

struct Device {
    mesh: Arc<Mesh>,
    ui: async_channel::Receiver<(u64, mesh::Event)>,
    events: async_channel::Receiver<Event>,
    _home: tempfile::TempDir,
}

impl Device {
    fn start(name: &str, port: u16) -> Self {
        let home = tempfile::tempdir_in("tests").unwrap();
        let (tx, ui) = async_channel::bounded(256);
        let mesh = Mesh::new(home.path(), tx, None, name.into()).unwrap();
        let events = mesh.peer_events();
        mesh.set_bootstrap(Some(vec![format!("127.0.0.1:{port}")]))
            .unwrap();
        let device = Self {
            mesh,
            ui,
            events,
            _home: home,
        };
        lan::start(device.mesh.clone(), 0);
        device.wait(
            "identity",
            |e| matches!(e, Event::Ready(k) if *k == device.mesh.key),
        );
        let n = device.mesh.network(false, vec![]).unwrap();
        device.wait(
            "LAN disabled",
            |e| matches!(e, Event::Reply(i, Ok(())) if *i == n),
        );
        device
    }

    fn wait(&self, label: &str, matches_event: impl Fn(&Event) -> bool) {
        until(label, || {
            while let Ok(e) = self.events.try_recv() {
                if let Event::Offline(error) | Event::Reply(_, Err(error)) = &e {
                    panic!("{error}");
                }
                if matches_event(&e) {
                    return true;
                }
            }
            false
        });
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        self.ui.close();
        self.events.close();
        for _ in 0..300 {
            if Arc::strong_count(&self.mesh) == 1 {
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
    }
}

#[test]
#[ignore = "Requires Node, the compiled Sandio-Peer.exe and piped child processes"]
fn two_meshes_over_hyperdht() {
    let (_net, port) = Testnet::start();
    let a = Device::start("Alice", port);
    let b = Device::start("Bob", port);
    assert_ne!(a.mesh.key, b.mesh.key);
    let room = Room::create("Friends").unwrap();
    let tag = room.tag();
    a.mesh.set_room(Some(room.clone()));
    a.wait(
        "owner",
        |e| matches!(e, Event::Room(r) if r.role.as_deref() == Some("owner")),
    );
    b.mesh.set_room(Some(Room::join(&room.code()).unwrap()));
    until("both prompts", || {
        a.mesh.pairing().is_some() && b.mesh.pairing().is_some()
    });
    let check = a.mesh.pairing().unwrap().check;
    assert_eq!(check, b.mesh.pairing().unwrap().check);
    a.mesh.answer(check, true).unwrap();
    assert_eq!(a.mesh.online(), 0);
    b.mesh.answer(check, true).unwrap();
    until("both members", || {
        a.mesh.online() == 1 && b.mesh.online() == 1
    });

    let id = "f1".repeat(16);
    let n = a
        .mesh
        .post_message(tag, "general", &id, "hello", None, None)
        .unwrap();
    a.wait("post", |e| matches!(e, Event::Reply(i, Ok(())) if *i == n));
    b.wait("replicated chat", |e| {
        matches!(e, Event::Messages(page)
        if page.channel == "general" && page.items.iter().any(|m|
            m.id == id && m.body == "hello" && m.author == peer::hex(&a.mesh.key)))
    });

    assert_eq!(b.mesh.measure(42), 1);
    until(
        "live round trip",
        || matches!(b.ui.try_recv(), Ok((_, mesh::Event::Tested(peer, 42, _))) if peer == mesh::peer_id(&a.mesh.key)),
    );
}
