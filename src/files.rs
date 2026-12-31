use anyhow::{Result, bail, ensure};
use std::{
    fs::File,
    io::Write,
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

pub fn safe_name(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_uppercase();
    !stem.is_empty()
        && name.len() <= 210
        && !name.ends_with([' ', '.'])
        && !name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
        && !name
            .chars()
            .any(|c| c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
        && !matches!(
            stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        )
        && !(stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit())
}
pub struct Incoming {
    file: NamedTempFile,
    pub name: String,
    pub size: u64,
    pub done: u64,
}
impl Incoming {
    pub fn new(dir: &Path, name: String, size: u64) -> Result<Self> {
        ensure!(safe_name(&name));
        std::fs::create_dir_all(dir)?;
        let file = tempfile::Builder::new()
            .prefix(".sandio-")
            .suffix(".part")
            .tempfile_in(dir)?;
        Ok(Self {
            file,
            name,
            size,
            done: 0,
        })
    }
    pub fn append(&mut self, data: &[u8]) -> Result<()> {
        ensure!(data.len() as u64 <= self.size - self.done);
        self.file.write_all(data)?;
        self.done += data.len() as u64;
        Ok(())
    }
    pub fn finish(self) -> Result<PathBuf> {
        ensure!(self.done == self.size);
        self.file.as_file().sync_all()?;
        let mut file = self.file;
        let dir = file.path().parent().unwrap().to_owned();
        let name = Path::new(&self.name);
        let stem = name.file_stem().unwrap().to_string_lossy();
        let ext = name
            .extension()
            .map(|e| format!(".{}", e.to_string_lossy()))
            .unwrap_or_default();
        #[cfg(windows)]
        if let Ok(mut mark) = File::create(format!("{}:Zone.Identifier", file.path().display())) {
            let _ = mark.write_all(b"[ZoneTransfer]\r\nZoneId=3\r\n");
        }
        for idx in 0..10000 {
            let dest = if idx == 0 {
                dir.join(name)
            } else {
                dir.join(format!("{stem} ({idx}){ext}"))
            };
            match file.persist_noclobber(&dest) {
                Ok(_) => return Ok(dest),
                Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => file = e.file,
                Err(e) => return Err(e.error.into()),
            }
        }
        bail!("Too many files with this name")
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bad_paths() {
        for name in [
            "../x",
            "C:\\x",
            "x:y",
            "CON.txt",
            "prn",
            "Lpt7",
            "photo\u{202e}exe",
            "..",
            "a.",
            "a ",
            "",
        ] {
            assert!(!safe_name(name));
        }
        assert!(safe_name("🎮 a.zip"));
    }
    #[test]
    fn partial_and_duplicates() {
        let dir = tempfile::tempdir().unwrap();
        let mut file = Incoming::new(dir.path(), "game.zip".into(), 2).unwrap();
        assert!(file.append(&[1, 2, 3]).is_err());
        assert!(file.finish().is_err());
        assert_eq!(dir.path().read_dir().unwrap().count(), 0);
        for n in 0..2 {
            let mut f = Incoming::new(dir.path(), "game.zip".into(), 1).unwrap();
            f.append(&[n]).unwrap();
            f.finish().unwrap();
        }
        assert_eq!(std::fs::read(dir.path().join("game.zip")).unwrap(), [0]);
        assert_eq!(std::fs::read(dir.path().join("game (1).zip")).unwrap(), [1]);
    }
}
