//! Paired peers can offer this build's signed Windows executable, never a path
//! or command. Download one chunk at a time, only while real-time media is idle.
use anyhow::{Context, Result, ensure};
use base64::prelude::*;
use ring::{digest, signature};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{Read, Seek, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tempfile::NamedTempFile;
const LIMIT: u32 = 48 << 20;
const PART: usize = 32 * 1024;
const META: &str = "Sandio.release";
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
#[derive(Clone, Serialize, Deserialize)]
pub struct Release {
    version: Version,
    length: u32,
    sha256: String,
    signature: String,
}
impl Release {
    fn message(&self) -> String {
        format!(
            "Sandio-Windows-x64/v1\n{}\n{}\n{}",
            label(self.version),
            self.length,
            self.sha256
        )
    }
    fn valid(&self, key: &[u8]) -> bool {
        if !(1..=LIMIT).contains(&self.length)
            || self.sha256.len() != 64
            || !self.sha256.bytes().all(|b| b.is_ascii_hexdigit())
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
struct Ready {
    file: NamedTempFile,
    release: Release,
}
pub struct Updates {
    pub enabled: AtomicBool,
    exe: PathBuf,
    key: Vec<u8>,
    current: Version,
    local: Option<Release>,
    busy: AtomicBool,
    ready: Mutex<Option<Ready>>,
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
    fn at(exe: PathBuf, key: Vec<u8>, current: Version) -> Arc<Self> {
        let local = File::open(exe.with_file_name(META))
            .ok()
            .and_then(|f| serde_json::from_reader::<_, Release>(f.take(2048)).ok())
            .filter(|r| {
                exe.file_name()
                    .is_some_and(|n| n.eq_ignore_ascii_case("Sandio.exe"))
                    && r.version == current
                    && r.valid(&key)
            });
        Arc::new(Self {
            enabled: AtomicBool::new(true),
            exe,
            key,
            current,
            local,
            busy: AtomicBool::default(),
            ready: Mutex::default(),
        })
    }
    pub fn offer(&self) -> Option<Release> {
        if self.enabled.load(Ordering::Relaxed) {
            self.local.clone()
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
        ensure!(self.enabled.load(Ordering::Relaxed));
        let mut guard = self.ready.lock().unwrap();
        let ready = guard.take().context("No verified build")?;
        self.replace(ready, |exe| {
            std::process::Command::new(exe)
                .args(std::env::args_os().skip(1))
                .spawn()?;
            Ok(())
        })
    }
    fn replace(&self, mut ready: Ready, start: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
        ensure!(ready.release.version > self.current && ready.release.valid(&self.key));
        ready.release.check(ready.file.as_file_mut())?;
        let local = self
            .local
            .as_ref()
            .context("Requires a signed installation")?;
        local.check(&mut File::open(&self.exe)?)?;
        let backup = self.exe.with_file_name("Sandio.previous.exe");
        let receipt = self.exe.with_file_name(META);
        let old = self.exe.with_file_name("Sandio.previous.release");
        if backup.exists() {
            let previous: Release = serde_json::from_reader(File::open(&old)?.take(2048))?;
            ensure!(previous.valid(&self.key) && previous.version < self.current);
            previous.check(&mut File::open(&backup)?)?;
            fs::remove_file(&backup)?;
        }
        crate::trust::write(&old, &serde_json::to_vec(local)?, false)?;
        fs::rename(&self.exe, &backup)?;
        let install = (|| -> Result<()> {
            let file = ready.file.persist_noclobber(&self.exe)?;
            drop(file);
            crate::trust::write(&receipt, &serde_json::to_vec(&ready.release)?, false)?;
            start(&self.exe)
        })();
        if install.is_err() {
            fs::rename(&backup, &self.exe)?;
            crate::trust::write(&receipt, &serde_json::to_vec(local)?, false)?;
        }
        install
    }
}
pub struct Exchange {
    service: Arc<Updates>,
    offered: Option<Release>,
    receiving: Option<Ready>,
    offset: u32,
    waiting: Option<Instant>,
    source: Option<File>,
    sent: u32,
}
impl Drop for Exchange {
    fn drop(&mut self) {
        self.abort();
    }
}
impl Exchange {
    pub fn new(service: Arc<Updates>, remote: Option<Release>) -> Self {
        let offered = remote.filter(|r| {
            service.local.is_some() && r.version > service.current && r.valid(&service.key)
        });
        Self {
            service,
            offered,
            receiving: None,
            offset: 0,
            waiting: None,
            source: None,
            sent: 0,
        }
    }
    fn abort(&mut self) {
        if self.receiving.take().is_some() {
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
            self.abort();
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
            let release = self.offered.take().unwrap();
            if self.service.available().is_some() {
                self.service.busy.store(false, Ordering::Release);
                return None;
            }
            let Ok(file) = NamedTempFile::new_in(self.service.exe.parent().unwrap()) else {
                self.service.busy.store(false, Ordering::Release);
                return None;
            };
            self.receiving = Some(Ready { file, release });
        }
        self.waiting = Some(Instant::now());
        let mut p = vec![10];
        p.extend(self.offset.to_le_bytes());
        Some(p)
    }
    pub fn serve(&mut self, packet: &[u8]) -> Option<Vec<u8>> {
        if !self.service.enabled.load(Ordering::Relaxed) {
            return None;
        }
        let release = self.service.local.as_ref()?;
        if packet.len() != 5
            || packet[1..] != self.sent.to_le_bytes()
            || self.sent >= release.length
        {
            return None;
        }
        if self.source.is_none() {
            let mut source = File::open(&self.service.exe).ok()?;
            release.check(&mut source).ok()?;
            self.source = Some(source);
        }
        let n = PART.min((release.length - self.sent) as usize);
        let mut block = vec![0; 5 + n];
        block[0] = 11;
        block[1..5].copy_from_slice(&self.sent.to_le_bytes());
        self.source.as_mut()?.read_exact(&mut block[5..]).ok()?;
        self.sent += n as u32;
        if self.sent == release.length {
            self.source = None;
        }
        Some(block)
    }
    pub fn retry_later(&mut self) {
        self.waiting = None;
    }
    pub fn accept(&mut self, packet: &[u8]) -> Result<bool> {
        if self.waiting.take().is_none() {
            return Ok(false);
        }
        let result = self.write(packet);
        if result.is_err() {
            self.abort();
        }
        result
    }
    fn write(&mut self, packet: &[u8]) -> Result<bool> {
        let pending = self.receiving.as_mut().context("No download")?;
        let n = PART.min((pending.release.length - self.offset) as usize);
        ensure!(packet.len() == 5 + n && packet[1..5] == self.offset.to_le_bytes());
        pending.file.write_all(&packet[5..])?;
        self.offset += n as u32;
        if self.offset != pending.release.length {
            return Ok(false);
        }
        pending.file.as_file().sync_all()?;
        pending.release.check(pending.file.as_file_mut())?;
        *self.service.ready.lock().unwrap() = self.receiving.take();
        self.service.busy.store(false, Ordering::Release);
        Ok(true)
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
            let mut release = Release {
                version: [0, v, 0],
                length: content.len() as u32,
                sha256: hex(digest::digest(&digest::SHA256, &content).as_ref()),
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
        for round in 0..3 {
            let mut client = Exchange::new(old.clone(), new.offer());
            let mut server = Exchange::new(new.clone(), old.offer());
            assert!(client.request(false).is_none());
            for i in 0..3 {
                let req = client.request(true).unwrap();
                assert!(client.request(true).is_none());
                let mut packet = server.serve(&req).unwrap();
                assert!(server.serve(&req).is_none());
                if round == 0 && i == 2 {
                    packet[5] ^= 1;
                    assert!(client.accept(&packet).is_err());
                    assert!(old.available().is_none());
                } else {
                    assert_eq!(client.accept(&packet).unwrap(), i == 2);
                }
            }
            if round == 0 {
                continue;
            }
            assert_eq!(old.available().unwrap(), "0.8.0");
            let ready = old.ready.lock().unwrap().take().unwrap();
            let result = old.replace(ready, |_| {
                ensure!(round == 2);
                Ok(())
            });
            assert_eq!(result.is_ok(), round == 2);
            let expected = if round == 2 { 8 } else { 7 };
            assert_eq!(fs::read(&old.exe).unwrap()[0], expected);
            let reloaded = Updates::at(old.exe.clone(), old.key.clone(), [0, expected as u32, 0]);
            reloaded
                .offer()
                .unwrap()
                .check(&mut File::open(&old.exe).unwrap())
                .unwrap();
        }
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
        service
            .offer()
            .unwrap()
            .check(&mut File::open(path).unwrap())
            .unwrap();
    }
}
