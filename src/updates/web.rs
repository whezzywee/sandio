//! Looks for new versions in Sandio's releases on GitHub. Nothing from there is trusted by
//! itself: the signature in the release record decides, as it does for friends' PCs.
use super::*;
use std::{ffi::c_void, ptr::null_mut};
use windows::{
    Win32::{
        Networking::WinHttp::*,
        UI::WindowsAndMessaging::{GetSystemMetrics, SM_SHUTTINGDOWN},
    },
    core::{HSTRING, PCWSTR, w},
};

pub const PAGE: &str = "https://github.com/whezzywee/sandio/releases/latest";
const NOTES: usize = 4096;

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub enum Stage {
    #[default]
    Idle,
    Checking,
    Newest,
    Found,
    /// Percent.
    Loading(u8),
    Failed,
}
#[derive(Clone, Default)]
pub struct News {
    pub stage: Stage,
    pub version: Option<String>,
    pub notes: String,
}
#[derive(Default)]
pub(super) struct State {
    news: News,
    running: bool,
    fetch: bool,
}
pub(super) struct Source {
    pub host: String,
    pub port: u16,
    pub secure: bool,
    /// Ends with the folder that has `latest/download` and `download`.
    pub path: String,
}
impl Default for Source {
    fn default() -> Self {
        Self {
            host: "github.com".into(),
            port: 443,
            secure: true,
            path: "/whezzywee/sandio/releases".into(),
        }
    }
}
struct Handle(*mut c_void);
impl Handle {
    fn new(p: *mut c_void) -> Result<Self> {
        if p.is_null() {
            return Err(windows::core::Error::from_thread().into());
        }
        Ok(Self(p))
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}
impl Source {
    /// Hands the file over in pieces. Windows follows GitHub's redirect to its storage and
    /// never leaves HTTPS for HTTP on the way.
    fn get(&self, file: &str, mut take: impl FnMut(&[u8]) -> Result<()>) -> Result<()> {
        let path = HSTRING::from(format!("{}/{file}", self.path));
        let host = HSTRING::from(self.host.as_str());
        let none = PCWSTR::null();
        unsafe {
            let session = Handle::new(WinHttpOpen(
                w!("Sandio"),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                none,
                none,
                0,
            ))?;
            WinHttpSetTimeouts(session.0, 15_000, 15_000, 15_000, 30_000)?;
            let connection = Handle::new(WinHttpConnect(session.0, &host, self.port, 0))?;
            let flags = if self.secure {
                WINHTTP_FLAG_SECURE
            } else {
                Default::default()
            };
            let request = Handle::new(WinHttpOpenRequest(
                connection.0,
                w!("GET"),
                &path,
                none,
                none,
                std::ptr::null(),
                flags,
            ))?;
            WinHttpSendRequest(request.0, None, None, 0, 0, 0)?;
            WinHttpReceiveResponse(request.0, null_mut())?;
            let (mut status, mut size) = (0u32, 4u32);
            WinHttpQueryHeaders(
                request.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                none,
                Some((&raw mut status).cast()),
                &mut size,
                null_mut(),
            )?;
            ensure!(status == 200, "The server answered {status}");
            let mut buf = vec![0u8; PART];
            loop {
                let mut n = 0;
                WinHttpReadData(request.0, buf.as_mut_ptr().cast(), PART as u32, &mut n)?;
                if n == 0 {
                    return Ok(());
                }
                take(&buf[..n as usize])?;
            }
        }
    }
    fn small(&self, file: &str, limit: usize) -> Result<Vec<u8>> {
        let mut all = Vec::new();
        self.get(file, |part| {
            ensure!(all.len() + part.len() <= limit, "Too long");
            all.extend_from_slice(part);
            Ok(())
        })?;
        Ok(all)
    }
}
fn plain(notes: &[u8]) -> String {
    let text = String::from_utf8_lossy(notes);
    let lines: Vec<String> = text
        .lines()
        .map(|l| l.chars().filter(|c| !c.is_control()).take(160).collect())
        .filter(|l: &String| !l.trim().is_empty())
        .take(12)
        .collect();
    lines.join("\n")
}
impl Updates {
    pub fn news(&self) -> News {
        self.web.lock().unwrap().news.clone()
    }
    fn stage(&self, stage: Stage) {
        self.web.lock().unwrap().news.stage = stage
    }
    /// A copy without a signed record next to it can say there is a new version, not install it.
    pub fn can_install(&self) -> bool {
        self.local.is_some()
    }
    /// Looks for a new version, and downloads it too with `fetch`.
    pub fn look(self: &Arc<Self>, fetch: bool) {
        {
            let mut web = self.web.lock().unwrap();
            web.fetch |= fetch;
            if web.running {
                return;
            }
            web.running = true;
            web.news.stage = Stage::Checking;
        }
        let me = self.clone();
        let work = move || {
            let stage = me.search().unwrap_or(Stage::Failed);
            let mut web = me.web.lock().unwrap();
            web.news.stage = stage;
            web.running = false;
            web.fetch = false;
        };
        if std::thread::Builder::new().spawn(work).is_err() {
            let mut web = self.web.lock().unwrap();
            web.running = false;
            web.news.stage = Stage::Failed;
        }
    }
    fn search(&self) -> Result<Stage> {
        let record = self.source.small("latest/download/Sandio.release", 2048)?;
        let release: Release = serde_json::from_slice(&record)?;
        ensure!(release.valid(&self.key), "Invalid signature");
        let version = label(release.version);
        if release.version <= self.current || self.skips(&version) {
            return Ok(Stage::Newest);
        }
        let notes = self
            .source
            .small(&format!("download/v{version}/notes.txt"), NOTES)
            .map(|n| plain(&n))
            .unwrap_or_default();
        {
            let mut web = self.web.lock().unwrap();
            web.news.version = Some(version);
            web.news.notes = notes;
        }
        let have = self
            .ready
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|r| r.release.version >= release.version);
        if !have && self.can_install() {
            // Pressing Update while this was looking counts too.
            let fetch = self.web.lock().unwrap().fetch;
            if fetch {
                self.fetch(release)?;
            }
        }
        Ok(Stage::Found)
    }
    fn fetch(&self, release: Release) -> Result<()> {
        // Friends don't start sending the same files meanwhile.
        let mine = !self.busy.swap(true, Ordering::AcqRel);
        let result = self.pull(release);
        if mine {
            self.busy.store(false, Ordering::Release);
        }
        *self.ready.lock().unwrap() = Some(result?);
        Ok(())
    }
    fn pull(&self, release: Release) -> Result<Ready> {
        self.stage(Stage::Loading(0));
        let dir = self.exe.parent().context("No folder")?;
        let total = u64::from(release.app.length) + u64::from(release.peer.length);
        let from = format!("download/v{}", label(release.version));
        let mut download = Download::new(dir, release)?;
        let mut held = Vec::with_capacity(PART * 2);
        for (i, file) in ["Sandio.exe", PEER].into_iter().enumerate() {
            let mut done = false;
            self.source.get(&format!("{from}/{file}"), |part| {
                held.extend_from_slice(part);
                while !held.is_empty() {
                    ensure!(!done, "Longer than announced");
                    let (at, _, n) = download.next().context("Longer than announced")?;
                    ensure!(at == i, "Longer than announced");
                    if held.len() < n {
                        break;
                    }
                    done = download.store(&held[..n])?;
                    held.drain(..n);
                    done |= download.next().is_none_or(|(at, ..)| at != i);
                    let percent = u64::from(download.offset) * 100 / total;
                    self.stage(Stage::Loading(percent as u8));
                }
                Ok(())
            })?;
            ensure!(done && held.is_empty(), "Shorter than announced");
        }
        Ok(download.staged)
    }
    /// Puts a finished download in place while Sandio closes. The next start is the new version.
    /// Anything unfinished goes away with its files.
    pub fn finish(&self) {
        *self.paused.lock().unwrap() = None;
        let ready = self.ready.lock().unwrap().take();
        // Windows ends programs at any moment while it shuts down.
        let calm = unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) } == 0;
        if let Some(ready) = ready
            && calm
            && self.on_exit.load(Ordering::Relaxed)
        {
            let _ = self.replace(ready, |_| Ok(()));
        }
    }
    pub(super) fn skips(&self, version: &str) -> bool {
        self.skipped.lock().unwrap().as_str() == version
    }
    /// Leaves one version out until somebody asks for it again. Empty for none.
    pub fn skip(&self, version: &str) {
        *self.skipped.lock().unwrap() = version.into();
        let mut ready = self.ready.lock().unwrap();
        if ready.as_ref().is_some_and(|r| label(r.release.version) == version) {
            *ready = None;
        }
        let mut web = self.web.lock().unwrap();
        if web.news.version.as_deref() == Some(version) {
            web.news = Default::default();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::BufRead, net::TcpListener};

    /// Serves one folder the way GitHub does, without the redirect.
    fn serve(dir: PathBuf) -> Source {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut line = String::new();
                let mut input = std::io::BufReader::new(stream.try_clone().unwrap());
                input.read_line(&mut line).unwrap();
                let mut rest = String::new();
                while input.read_line(&mut rest).unwrap() > 2 {
                    rest.clear();
                }
                let name = line.split(' ').nth(1).unwrap().rsplit('/').next().unwrap();
                let (code, body) = match fs::read(dir.join(name)) {
                    Ok(body) => ("200 OK", body),
                    Err(_) => ("404 Not Found", vec![]),
                };
                let head = format!(
                    "HTTP/1.1 {code}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&body);
            }
        });
        Source {
            host: "127.0.0.1".into(),
            port,
            secure: false,
            path: "/releases".into(),
        }
    }
    fn settle(u: &Arc<Updates>, fetch: bool) -> Stage {
        u.look(fetch);
        let until = Instant::now() + Duration::from_secs(10);
        while u.web.lock().unwrap().running {
            assert!(Instant::now() < until);
            std::thread::sleep(Duration::from_millis(5));
        }
        u.news().stage
    }
    #[test]
    fn from_the_release_page() {
        let temp = tempfile::tempdir().unwrap();
        let (mut old, new) = super::super::tests::sample(&temp);
        let site = new.exe.parent().unwrap().to_owned();
        fs::write(site.join("notes.txt"), "Better calls\n\n\x07Faster\n").unwrap();
        Arc::get_mut(&mut old).unwrap().source = serve(site.clone());

        // Only looking.
        assert_eq!(settle(&old, false), Stage::Found);
        assert!(old.available().is_none());
        assert_eq!(old.news().version.as_deref(), Some("0.8.0"));
        assert_eq!(old.news().notes, "Better calls\nFaster");
        // A version somebody doesn't want stays away until they ask again.
        old.skip("0.8.0");
        assert_eq!(settle(&old, true), Stage::Newest);
        assert!(old.available().is_none());
        old.skip("");

        // Changed, cut short or longer than announced.
        let engine = fs::read(site.join(PEER)).unwrap();
        for bad in [
            [&[1], &engine[1..]].concat(),
            engine[1..].to_vec(),
            [&engine[..], &[1]].concat(),
            vec![],
        ] {
            fs::write(site.join("other"), &bad).unwrap();
            let mut source = serve(site.clone());
            source.path = "/releases".into();
            fs::rename(site.join(PEER), site.join("good")).unwrap();
            fs::rename(site.join("other"), site.join(PEER)).unwrap();
            assert_eq!(settle(&old, true), Stage::Failed);
            assert!(old.available().is_none());
            assert!(!old.busy.load(Ordering::Relaxed));
            fs::rename(site.join("good"), site.join(PEER)).unwrap();
        }
        assert_eq!(settle(&old, true), Stage::Found);
        assert_eq!(old.available().as_deref(), Some("0.8.0"));
        let count = || fs::read_dir(old.exe.parent().unwrap()).unwrap().count();
        // Without permission it only tidies up.
        old.on_exit.store(false, Ordering::Relaxed);
        assert_eq!(count(), 5);
        old.finish();
        assert_eq!((count(), fs::read(&old.exe).unwrap()[0]), (3, 7));
        old.on_exit.store(true, Ordering::Relaxed);
        assert_eq!(settle(&old, true), Stage::Found);
        old.finish();
        assert_eq!(fs::read(&old.exe).unwrap()[0], 8);
        assert_eq!(fs::read(old.exe.with_file_name(PEER)).unwrap()[0], 28);
        // Nothing is left behind, and doing it twice changes nothing.
        old.finish();
        let left = old.exe.with_file_name("Sandio-update-old");
        let file = File::create(&left).unwrap();
        file.set_modified(std::time::SystemTime::now() - Duration::from_secs(90_000))
            .unwrap();
        drop(file);
        fs::write(old.exe.with_file_name("Sandio-update-new"), "").unwrap();
        let after = Updates::at(old.exe.clone(), old.key.clone(), [0, 8, 0]);
        assert!(after.can_install());
        let names: Vec<_> = fs::read_dir(old.exe.parent().unwrap()).unwrap().collect();
        // The new version with its record, the previous one, and somebody's running download.
        assert_eq!(names.len(), 7, "{names:?}");
        assert!(!left.exists());
    }
    #[test]
    fn refuses_other_signatures_and_missing_pages() {
        let temp = tempfile::tempdir().unwrap();
        let (mut old, new) = super::super::tests::sample(&temp);
        let other = tempfile::tempdir().unwrap();
        let (_, stranger) = super::super::tests::sample(&other);
        let u = Arc::get_mut(&mut old).unwrap();
        u.source = serve(stranger.exe.parent().unwrap().into());
        assert_eq!(settle(&old, true), Stage::Failed);
        assert!(old.news().version.is_none());
        Arc::get_mut(&mut old).unwrap().source = serve(other.path().into());
        assert_eq!(settle(&old, true), Stage::Failed);
        // The newest copy has nothing to do.
        let mut new = new;
        let site = new.exe.parent().unwrap().to_owned();
        Arc::get_mut(&mut new).unwrap().source = serve(site);
        assert_eq!(settle(&new, true), Stage::Newest);
    }
    /// The published release, with the real key: cargo test published -- --ignored
    #[test]
    #[ignore = "Needs the internet and a published release"]
    fn published_release() {
        let temp = tempfile::tempdir().unwrap();
        let (mut old, _) = super::super::tests::sample(&temp);
        let u = Arc::get_mut(&mut old).unwrap();
        u.source = Source::default();
        u.key = BASE64_STANDARD
            .decode(include_str!("../release.pub").trim())
            .unwrap();
        old.look(true);
        let until = Instant::now() + Duration::from_secs(300);
        while old.web.lock().unwrap().running && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(100));
        }
        let news = old.news();
        println!("{:?} {:?}\n{}", news.stage, news.version, news.notes);
        assert_eq!(old.available(), news.version);
        assert!(old.available().is_some());
    }
}
