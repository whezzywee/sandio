//! One signed pair, transferred app first, one chunk per idle request.
use anyhow::{Context, Result, ensure};
use base64::prelude::*;
use ring::{digest, signature};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{Read, Seek, SeekFrom, Write},
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tempfile::NamedTempFile;
pub mod web;
const APP_LIMIT: u32 = 48 << 20;
// The Bare build is 59 MiB today. Installed copies enforce this on later releases.
const PEER_LIMIT: u32 = 96 << 20;
const PEER: &str = "Sandio-Peer.exe";
// Keep v1 backups separate so they never participate in pair recovery.
const OLD_APP: &str = "Sandio.v2.previous.exe";
const OLD_PEER: &str = "Sandio-Peer.previous.exe";
const OLD_META: &str = "Sandio.v2.previous.release";
const PART: usize = 32 * 1024;
const META: &str = "Sandio.release";
const PARTIAL: &str = "Sandio-update-";
type Version = [u32; 3];
fn label(v: Version) -> String {
    format!("{}.{}.{}", v[0], v[1], v[2])
}
fn installed() -> Version {
    [
        env!("CARGO_PKG_VERSION_MAJOR"),
        env!("CARGO_PKG_VERSION_MINOR"),
        env!("CARGO_PKG_VERSION_PATCH"),
    ]
    .map(|v| v.parse().unwrap())
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Artifact {
    length: u32,
    sha256: String,
}
impl Artifact {
    fn valid(&self, limit: u32) -> bool {
        (1..=limit).contains(&self.length)
            && self.sha256.len() == 64
            && self.sha256.bytes().all(|b| b.is_ascii_hexdigit())
    }
    fn open(&self, path: &Path) -> Result<File> {
        // Keep the verified handle for serving. Allow rename, never concurrent writes.
        let mut file = File::options().read(true).share_mode(1 | 4).open(path)?;
        self.check(&mut file)?;
        Ok(file)
    }
    fn check(&self, file: &mut File) -> Result<()> {
        ensure!(file.metadata()?.len() == u64::from(self.length));
        file.rewind()?;
        let mut digest = digest::Context::new(&digest::SHA256);
        let mut buf = [0; PART];
        let mut remaining = self.length as usize;
        while remaining > 0 {
            let n = remaining.min(PART);
            file.read_exact(&mut buf[..n])?;
            remaining -= n;
            digest.update(&buf[..n]);
        }
        ensure!(
            hex(digest.finish().as_ref()) == self.sha256,
            "Release hash mismatch"
        );
        file.rewind()?;
        Ok(())
    }
}
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect()
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Release {
    version: Version,
    app: Artifact,
    peer: Artifact,
    signature: String,
}
impl Release {
    fn message(&self) -> String {
        format!(
            "Sandio-Windows-x64/v2\n{}\n{}\n{}\n{}\n{}",
            label(self.version),
            self.app.length,
            self.app.sha256,
            self.peer.length,
            self.peer.sha256
        )
    }
    fn valid(&self, key: &[u8]) -> bool {
        if !self.app.valid(APP_LIMIT) || !self.peer.valid(PEER_LIMIT) || self.signature.len() != 88
        {
            return false;
        }
        let Ok(sig) = BASE64_STANDARD.decode(&self.signature) else {
            return false;
        };
        signature::UnparsedPublicKey::new(&signature::ECDSA_P256_SHA256_FIXED, key)
            .verify(self.message().as_bytes(), &sig)
            .is_ok()
    }
    fn read(path: &Path, key: &[u8]) -> Result<Self> {
        let file = File::open(path)?;
        ensure!(file.metadata()?.len() <= 2048);
        let release: Self = serde_json::from_reader(file.take(2048))?;
        ensure!(release.valid(key));
        Ok(release)
    }
    fn verify(&self, exe: &Path) -> Result<[File; 2]> {
        Ok([
            self.app.open(exe)?,
            self.peer.open(&exe.with_file_name(PEER))?,
        ])
    }
    fn chunk(&self, offset: u32) -> Option<(usize, u32, usize)> {
        let (i, pos, len) = if offset < self.app.length {
            (0, offset, self.app.length)
        } else {
            (1, offset - self.app.length, self.peer.length)
        };
        (pos < len).then(|| (i, pos, PART.min((len - pos) as usize)))
    }
}
fn partial(dir: &Path) -> std::io::Result<NamedTempFile> {
    tempfile::Builder::new().prefix(PARTIAL).tempfile_in(dir)
}
/// Downloads that a crash or a power loss left behind. Another copy may still be using a
/// recent one.
fn tidy(dir: &Path) {
    for file in fs::read_dir(dir).into_iter().flatten().flatten() {
        let old = file
            .metadata()
            .and_then(|m| m.modified())
            .is_ok_and(|t| t.elapsed().is_ok_and(|e| e > Duration::from_secs(24 * 3600)));
        if old && file.file_name().to_string_lossy().starts_with(PARTIAL) {
            let _ = fs::remove_file(file.path());
        }
    }
}
struct Ready {
    files: [NamedTempFile; 2],
    release: Release,
}
struct Download {
    staged: Ready,
    offset: u32,
    hash: digest::Context,
}
impl Download {
    fn new(dir: &Path, release: Release) -> Result<Self> {
        Ok(Self {
            staged: Ready {
                files: [partial(dir)?, partial(dir)?],
                release,
            },
            offset: 0,
            hash: digest::Context::new(&digest::SHA256),
        })
    }
    fn write(&mut self, packet: &[u8]) -> Result<bool> {
        ensure!(
            packet.len() > 5 && packet[0] == 11 && packet[1..5] == self.offset.to_le_bytes()
        );
        self.store(&packet[5..])
    }
    fn next(&self) -> Option<(usize, u32, usize)> {
        self.staged.release.chunk(self.offset)
    }
    fn store(&mut self, data: &[u8]) -> Result<bool> {
        let (i, pos, n) = self.next().context("Invalid offset")?;
        ensure!(data.len() == n);
        let r = &self.staged.release;
        let file = &mut self.staged.files[i];
        file.write_all(data)?;
        self.hash.update(data);
        self.offset += n as u32;
        let part = [&r.app, &r.peer][i];
        if pos + n as u32 != part.length {
            return Ok(false);
        }
        let hash = std::mem::replace(&mut self.hash, digest::Context::new(&digest::SHA256));
        ensure!(
            hex(hash.finish().as_ref()) == part.sha256,
            "Release hash mismatch"
        );
        file.as_file().sync_all()?;
        Ok(i == 1)
    }
}
struct Local {
    release: Release,
    files: Mutex<[File; 2]>,
}
pub struct Updates {
    pub enabled: AtomicBool,
    /// Install a finished download while Sandio closes.
    pub on_exit: AtomicBool,
    exe: PathBuf,
    key: Vec<u8>,
    current: Version,
    local: Option<Local>,
    paused: Mutex<Option<Download>>,
    busy: AtomicBool,
    ready: Mutex<Option<Ready>>,
    source: web::Source,
    web: Mutex<web::State>,
    skipped: Mutex<String>,
}
impl Updates {
    pub fn open() -> Arc<Self> {
        let key = BASE64_STANDARD
            .decode(include_str!("release.pub").trim())
            .expect("release key");
        Self::at(
            std::env::current_exe().unwrap_or_default(),
            key,
            installed(),
        )
    }
    fn at(mut exe: PathBuf, key: Vec<u8>, current: Version) -> Arc<Self> {
        // A power loss between the two app renames leaves only the backup launchable.
        if exe
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case(OLD_APP))
            && let Ok(release) = Release::read(&exe.with_file_name(OLD_META), &key)
            && release.version == current
            && release.app.open(&exe).is_ok()
            && release.peer.open(&exe.with_file_name(OLD_PEER)).is_ok()
            && let Ok(false) = exe.with_file_name("Sandio.exe").try_exists()
            && fs::rename(&exe, exe.with_file_name("Sandio.exe")).is_ok()
        {
            exe.set_file_name("Sandio.exe");
        }
        let local = Self::load(&exe, &key, current).ok();
        if let Some(dir) = exe.parent().filter(|_| local.is_some()) {
            tidy(dir)
        }
        Arc::new(Self {
            enabled: AtomicBool::new(true),
            on_exit: AtomicBool::new(true),
            exe,
            key,
            current,
            local,
            paused: Mutex::default(),
            busy: AtomicBool::default(),
            ready: Mutex::default(),
            source: Default::default(),
            web: Mutex::default(),
            skipped: Mutex::default(),
        })
    }
    fn load(exe: &Path, key: &[u8], current: Version) -> Result<Local> {
        ensure!(
            exe.file_name()
                .is_some_and(|n| n.eq_ignore_ascii_case("Sandio.exe"))
        );
        let receipt = exe.with_file_name(META);
        if let Ok(release) = Release::read(&receipt, key)
            && release.version == current
            && let Ok(files) = release.verify(exe)
        {
            return Ok(Local {
                release,
                files: Mutex::new(files),
            });
        }
        // If the old app is still running on next launch, the swap never committed.
        let release = Release::read(&exe.with_file_name(OLD_META), key)?;
        ensure!(release.version == current);
        let app = release.app.open(exe)?;
        let backup = exe.with_file_name(OLD_PEER);
        let peer = release.peer.open(&backup)?;
        fs::rename(backup, exe.with_file_name(PEER))?;
        crate::trust::write(&receipt, &serde_json::to_vec(&release)?, false)?;
        Ok(Local {
            release,
            files: Mutex::new([app, peer]),
        })
    }
    pub fn offer(&self) -> Option<Release> {
        if self.enabled.load(Ordering::Relaxed) {
            self.local.as_ref().map(|local| local.release.clone())
        } else {
            None
        }
    }
    pub fn available(&self) -> Option<String> {
        self.ready
            .lock()
            .unwrap()
            .as_ref()
            .map(|r| label(r.release.version))
    }
    pub fn restart(&self) -> Result<()> {
        let ready = self.ready.lock().unwrap().take();
        let ready = ready.context("No verified build")?;
        self.replace(ready, |exe| {
            std::process::Command::new(exe)
                .args(std::env::args_os().skip(1))
                .spawn()?;
            Ok(())
        })
    }
    fn replace(&self, ready: Ready, start: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
        ensure!(ready.release.version > self.current && ready.release.valid(&self.key));
        let [mut app, mut peer] = ready.files;
        ready.release.app.check(app.as_file_mut())?;
        ready.release.peer.check(peer.as_file_mut())?;
        let local = &self
            .local
            .as_ref()
            .context("Requires a signed installation")?
            .release;
        let _verified = local.verify(&self.exe)?;
        let engine = self.exe.with_file_name(PEER);
        let backup = self.exe.with_file_name(OLD_APP);
        let backup_peer = self.exe.with_file_name(OLD_PEER);
        let receipt = self.exe.with_file_name(META);
        let old = self.exe.with_file_name(OLD_META);
        if backup.try_exists()? || backup_peer.try_exists()? {
            let previous = Release::read(&old, &self.key)?;
            ensure!(previous.version < self.current);
            for (path, artifact) in [(&backup, &previous.app), (&backup_peer, &previous.peer)] {
                if path.try_exists()? {
                    artifact.open(path)?;
                    fs::remove_file(path)?;
                }
            }
        }
        let original = serde_json::to_vec(local)?;
        crate::trust::write(&old, &original, false)?;
        fs::rename(&engine, &backup_peer)?;
        let mut moved_app = false;
        let install = (|| -> Result<()> {
            drop(peer.persist_noclobber(&engine)?);
            crate::trust::write(&receipt, &serde_json::to_vec(&ready.release)?, false)?;
            fs::rename(&self.exe, &backup)?;
            moved_app = true;
            drop(app.persist_noclobber(&self.exe)?);
            start(&self.exe)
        })();
        if install.is_err() {
            // Attempt every restore even if another path is temporarily locked.
            let restore_app = if moved_app {
                fs::rename(backup, &self.exe)
            } else {
                Ok(())
            };
            let restore_peer = fs::rename(backup_peer, engine);
            let restore_receipt = crate::trust::write(&receipt, &original, false);
            restore_app?;
            restore_peer?;
            restore_receipt?;
        }
        install
    }
}
pub struct Exchange {
    service: Arc<Updates>,
    offered: Option<Release>,
    receiving: Option<Download>,
    waiting: Option<Instant>,
    sent: Option<u32>,
}
impl Drop for Exchange {
    fn drop(&mut self) {
        self.pause();
    }
}
impl Exchange {
    pub fn new(service: Arc<Updates>, remote: Option<Release>) -> Self {
        let offered = remote.filter(|r| {
            service.local.is_some() && r.version > service.current
                && !service.skips(&label(r.version))
                && r.valid(&service.key)
        });
        Self {
            service,
            offered,
            receiving: None,
            waiting: None,
            sent: None,
        }
    }
    fn pause(&mut self) {
        if let Some(download) = self.receiving.take() {
            *self.service.paused.lock().unwrap() = Some(download);
            self.service.busy.store(false, Ordering::Release);
        }
        self.waiting = None;
    }
    pub fn request(&mut self, idle: bool) -> Option<Vec<u8>> {
        if !self.service.enabled.load(Ordering::Relaxed)
            || self
                .waiting
                .is_some_and(|at| at.elapsed() > Duration::from_secs(15))
        {
            self.pause();
            return None;
        }
        if !idle || self.waiting.is_some() {
            return None;
        }
        if self.receiving.is_none() {
            self.offered.as_ref()?;
            if self.service.busy.swap(true, Ordering::AcqRel) {
                return None;
            }
            let release = self.offered.take()?;
            if self.service.available().is_some() {
                self.service.busy.store(false, Ordering::Release);
                return None;
            }
            self.receiving = self
                .service
                .paused
                .lock()
                .unwrap()
                .take()
                .filter(|d| d.staged.release == release)
                .or_else(|| Download::new(self.service.exe.parent()?, release).ok());
            if self.receiving.is_none() {
                self.service.busy.store(false, Ordering::Release);
                return None;
            }
        }
        self.waiting = Some(Instant::now());
        let mut p = vec![10];
        p.extend(self.receiving.as_ref()?.offset.to_le_bytes());
        Some(p)
    }
    pub fn serve(&mut self, packet: &[u8]) -> Option<Vec<u8>> {
        if !self.service.enabled.load(Ordering::Relaxed) || packet.first() != Some(&10) {
            return None;
        }
        let local = self.service.local.as_ref()?;
        let offset = u32::from_le_bytes(packet[1..].try_into().ok()?);
        let (i, pos, n) = local.release.chunk(offset)?;
        if self.sent.is_some_and(|next| next != offset) || !(pos as usize).is_multiple_of(PART) {
            return None;
        }
        let mut block = vec![0; 5 + n];
        block[0] = 11;
        block[1..5].copy_from_slice(&offset.to_le_bytes());
        let file = &mut local.files.lock().unwrap()[i];
        file.seek(SeekFrom::Start(pos.into())).ok()?;
        file.read_exact(&mut block[5..]).ok()?;
        self.sent = Some(offset + n as u32);
        Some(block)
    }
    pub fn retry_later(&mut self) {
        self.waiting = None;
    }
    pub fn accept(&mut self, packet: &[u8]) -> Result<bool> {
        if self.waiting.take().is_none() {
            return Ok(false);
        }
        let result = self
            .receiving
            .as_mut()
            .context("No download")?
            .write(packet);
        if matches!(result, Ok(false)) {
            return result;
        }
        let download = self.receiving.take().unwrap();
        if result.is_ok() {
            *self.service.ready.lock().unwrap() = Some(download.staged);
        }
        self.service.busy.store(false, Ordering::Release);
        result
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use ring::{
        rand::SystemRandom,
        signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair},
    };
    pub(crate) fn sample(temp: &tempfile::TempDir) -> (Arc<Updates>, Arc<Updates>) {
        let rng = SystemRandom::new();
        let alg = &ECDSA_P256_SHA256_FIXED_SIGNING;
        let doc = EcdsaKeyPair::generate_pkcs8(alg, &rng).unwrap();
        let key = EcdsaKeyPair::from_pkcs8(alg, doc.as_ref(), &rng).unwrap();
        let make = |v: u32| {
            let dir = temp.path().join(v.to_string());
            fs::create_dir(&dir).unwrap();
            let exe = dir.join("Sandio.exe");
            let content = vec![v as u8; PART * 2 + 17];
            fs::write(&exe, &content).unwrap();
            let engine = vec![v as u8 + 20; PART + 3];
            fs::write(dir.join(PEER), &engine).unwrap();
            let artifact = |bytes: &[u8]| Artifact {
                length: bytes.len() as u32,
                sha256: hex(digest::digest(&digest::SHA256, bytes).as_ref()),
            };
            let mut release = Release {
                version: [0, v, 0],
                app: artifact(&content),
                peer: artifact(&engine),
                signature: String::new(),
            };
            release.signature = BASE64_STANDARD.encode(
                key.sign(&rng, release.message().as_bytes())
                    .unwrap()
                    .as_ref(),
            );
            fs::write(dir.join(META), serde_json::to_vec(&release).unwrap()).unwrap();
            Updates::at(exe, key.public_key().as_ref().to_vec(), release.version)
        };
        (make(7), make(8))
    }
    #[test]
    fn signed_transfer_and_recovery() {
        let temp = tempfile::tempdir().unwrap();
        let (old, new) = sample(&temp);
        let mut forged = new.offer().unwrap();
        forged.version = [0, 9, 0];
        assert!(
            Exchange::new(old.clone(), Some(forged))
                .request(true)
                .is_none()
        );
        assert!(
            Exchange::new(new.clone(), old.offer())
                .request(true)
                .is_none()
        );
        for round in 0..4 {
            let mut client = Exchange::new(old.clone(), new.offer());
            let mut server = Exchange::new(new.clone(), old.offer());
            for i in 0..5 {
                if i == 4 {
                    drop(client);
                    client = Exchange::new(old.clone(), new.offer());
                    server = Exchange::new(new.clone(), old.offer());
                }
                assert!(client.request(false).is_none());
                let req = client.request(true).unwrap();
                assert!(client.request(true).is_none());
                let mut packet = server.serve(&req).unwrap();
                assert!(server.serve(&req).is_none());
                if (round == 0 && i == 2) || (round == 1 && i == 4) {
                    packet[5] ^= 1;
                    assert!(client.accept(&packet).is_err());
                    assert!(old.available().is_none());
                    break;
                }
                assert_eq!(client.accept(&packet).unwrap(), i == 4);
            }
            if round < 2 {
                continue;
            }
            assert_eq!(old.available().unwrap(), "0.8.0");
            let ready = old.ready.lock().unwrap().take().unwrap();
            let result = old.replace(ready, |exe| {
                new.offer().unwrap().verify(exe)?;
                ensure!(round == 3);
                Ok(())
            });
            assert_eq!(result.is_ok(), round == 3);
            let expected = if round == 3 { 8 } else { 7 };
            assert_eq!(fs::read(&old.exe).unwrap()[0], expected);
            assert_eq!(
                fs::read(old.exe.with_file_name(PEER)).unwrap()[0],
                expected + 20
            );
            let reloaded = Updates::at(old.exe.clone(), old.key.clone(), [0, expected as u32, 0]);
            assert!(reloaded.offer().is_some());
        }
    }
    #[test]
    fn interrupted_swap_restores_engine_and_receipt() {
        let temp = tempfile::tempdir().unwrap();
        let (old, new) = sample(&temp);
        let path = |name| old.exe.with_file_name(name);
        fs::copy(path(META), path(OLD_META)).unwrap();
        fs::rename(path(PEER), path(OLD_PEER)).unwrap();
        fs::copy(new.exe.with_file_name(PEER), path(PEER)).unwrap();
        fs::copy(new.exe.with_file_name(META), path(META)).unwrap();
        fs::rename(&old.exe, path(OLD_APP)).unwrap();
        let recovered = Updates::at(path(OLD_APP), old.key.clone(), old.current);
        assert!(recovered.offer() == old.offer());
        assert!(Release::read(&path(META), &old.key).unwrap() == old.offer().unwrap());
        old.offer().unwrap().verify(&old.exe).unwrap();
    }
    #[test]
    fn locked_app_rolls_back_partial_swap() {
        let temp = tempfile::tempdir().unwrap();
        let (old, new) = sample(&temp);
        let mut client = Exchange::new(old.clone(), new.offer());
        let mut server = Exchange::new(new.clone(), old.offer());
        while let Some(request) = client.request(true) {
            let packet = server.serve(&request).unwrap();
            if client.accept(&packet).unwrap() {
                break;
            }
        }
        let ready = old.ready.lock().unwrap().take().unwrap();
        let _lock = File::options()
            .read(true)
            .share_mode(1)
            .open(&old.exe)
            .unwrap();
        assert!(old.replace(ready, |_| panic!("app was locked")).is_err());
        assert!(
            Release::read(&old.exe.with_file_name(META), &old.key).unwrap() == old.offer().unwrap()
        );
        old.offer().unwrap().verify(&old.exe).unwrap();
        assert!(!old.exe.with_file_name(OLD_PEER).exists());
    }
    #[test]
    fn refuse_legacy_and_changed_engine() {
        let temp = tempfile::tempdir().unwrap();
        let (old, new) = sample(&temp);
        let mut release = new.offer().unwrap();
        let legacy = serde_json::json!({"version": release.version, "length": release.app.length,
            "sha256": release.app.sha256, "signature": release.signature});
        assert!(serde_json::from_value::<Release>(legacy).is_err());
        release.peer.length += 1;
        assert!(!release.valid(&old.key));
        release.peer.length -= 1;
        release.peer.sha256 = release.app.sha256.clone();
        assert!(!release.valid(&old.key));
        let exe = new.exe.clone();
        drop(new);
        fs::write(exe.with_file_name(PEER), vec![1; PART + 3]).unwrap();
        assert!(
            Updates::at(exe, old.key.clone(), release.version)
                .offer()
                .is_none()
        );
    }
    #[test]
    #[ignore = "Run after packaging"]
    fn packaged_release() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(
            "dist/Sandio-{}.{}/Sandio.exe",
            installed()[0],
            installed()[1]
        ));
        let key = BASE64_STANDARD
            .decode(include_str!("release.pub").trim())
            .unwrap();
        let service = Updates::at(path.clone(), key, installed());
        service.offer().unwrap().verify(&path).unwrap();
    }
}
