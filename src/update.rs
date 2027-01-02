use anyhow::{Context, Result, ensure};
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::PathBuf,
    time::Duration,
};

const API: &str = "https://api.github.com/repos/likDanil/NoteRust/releases/latest";
const ASSET: &str = "NoteRust-windows-x86_64.exe";
const LIMIT: u64 = 150 * 1024 * 1024;
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
    digest: Option<String>,
}

pub struct Download {
    pub version: Version,
    file: tempfile::NamedTempFile,
    exe: PathBuf,
}

fn select(release: Release, current: &str) -> Result<Option<(Version, Asset)>> {
    if release.draft || release.prerelease {
        return Ok(None);
    }
    let version = Version::parse(
        release
            .tag_name
            .strip_prefix('v')
            .context("Неверная метка релиза")?,
    )?;
    if !version.pre.is_empty() || !version.build.is_empty() || version <= Version::parse(current)? {
        return Ok(None);
    }
    let asset = release
        .assets
        .into_iter()
        .find(|a| a.name == ASSET)
        .context("В релизе отсутствует EXE для Windows x64")?;
    ensure!(
        (1..=LIMIT).contains(&asset.size),
        "Недопустимый размер обновления"
    );
    Ok(Some((version, asset)))
}

fn verify(mut src: impl Read, mut dest: impl Write, asset: &Asset) -> Result<()> {
    let digest = asset
        .digest
        .as_deref()
        .context("GitHub не передал SHA-256")?;
    let mut sha = Sha256::new();
    let mut buf = [0; 65536];
    let mut size = 0;
    loop {
        let n = src.read(&mut buf)?;
        if n == 0 {
            break;
        }
        size += n as u64;
        ensure!(size <= asset.size, "Размер файла превышает ожидаемый");
        sha.update(&buf[..n]);
        dest.write_all(&buf[..n])?;
    }
    ensure!(size == asset.size, "Загрузка прервана");
    ensure!(
        format!("sha256:{:x}", sha.finalize()) == digest,
        "SHA-256 не совпадает"
    );
    Ok(())
}

pub fn check() -> Result<Option<Download>> {
    ensure!(
        cfg!(all(windows, target_arch = "x86_64")),
        "Обновления доступны для Windows x64"
    );
    let agent = ureq::AgentBuilder::new()
        .https_only(true)
        .user_agent(concat!("NoteRust/", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(120))
        .build();
    let response = match agent.get(API).timeout(Duration::from_secs(12)).call() {
        Ok(r) => r,
        Err(ureq::Error::Status(404, _)) => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let release = serde_json::from_reader(response.into_reader().take(2 * 1024 * 1024))?;
    let Some((version, asset)) = select(release, VERSION)? else {
        return Ok(None);
    };
    let exe = std::env::current_exe()?.canonicalize()?;
    let mut file =
        tempfile::NamedTempFile::new_in(exe.parent().context("Нет каталога приложения")?)
            .context("Нет доступа к папке NoteRust")?;
    let url = format!("https://github.com/likDanil/NoteRust/releases/download/v{version}/{ASSET}");
    let response = agent.get(&url).call()?;
    verify(response.into_reader(), &mut file, &asset)?;
    file.as_file().sync_all()?;
    Ok(Some(Download { version, file, exe }))
}

impl Download {
    // Finish the swap synchronously so quitting during download never interrupts replacement.
    pub fn install(self) -> Result<PathBuf> {
        let dir = tempfile::tempdir_in(self.exe.parent().context("Нет каталога приложения")?)?;
        let backup = dir.path().join("previous.exe");
        fs::hard_link(&self.exe, &backup).or_else(|_| fs::copy(&self.exe, &backup).map(|_| ()))?;
        if let Err(e) = self_replace::self_replace(self.file.path()) {
            if !self.exe.exists() && fs::rename(&backup, &self.exe).is_err() {
                let path = dir.keep();
                anyhow::bail!("Резервная копия в {}: {e}", path.display());
            }
            return Err(e.into());
        }
        // Windows may report a different path for the running image after replacement.
        Ok(self.exe)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(tag: &str) -> Release {
        Release {
            tag_name: tag.into(),
            draft: false,
            prerelease: false,
            assets: vec![Asset {
                name: ASSET.into(),
                size: 3,
                digest: Some(
                    "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
                        .into(),
                ),
            }],
        }
    }
    #[test]
    fn stable_upgrade_only() {
        for tag in ["v0.9.9", "v1.0.0", "v1.1.0-beta.1"] {
            assert!(select(sample(tag), "1.0.0").unwrap().is_none());
        }
        let mut r = sample("v1.10.0");
        r.draft = true;
        assert!(select(r, "1.9.0").unwrap().is_none());
        assert!(select(sample("v1.10.0"), "1.9.0").unwrap().is_some());
        let mut r = sample("v1.1.0");
        r.assets.clear();
        assert!(select(r, "1.0.0").is_err());
    }
    #[test]
    fn reject_corrupt_or_incomplete() {
        let mut a = sample("v1.0.0").assets.remove(0);
        verify(&b"abc"[..], std::io::sink(), &a).unwrap();
        for bad in ["ab", "abd", "abcd"] {
            assert!(verify(bad.as_bytes(), std::io::sink(), &a).is_err());
        }
        a.digest = None;
        assert!(verify(&b"abc"[..], std::io::sink(), &a).is_err());
    }
    #[test]
    #[cfg(windows)]
    fn replace_running_copy() {
        // Only the disposable copy created by the parent test may replace itself.
        let exe = std::env::current_exe().unwrap();
        if exe.file_name().unwrap() == "noterust-swap-test.exe"
            && exe.parent().unwrap().join("test-only").is_file()
        {
            let mut file = tempfile::NamedTempFile::new_in(exe.parent().unwrap()).unwrap();
            std::io::copy(&mut fs::File::open(&exe).unwrap(), &mut file).unwrap();
            file.write_all(b"new-version").unwrap();
            let installed = Download {
                version: Version::new(1, 2, 3),
                file,
                exe,
            }
            .install()
            .unwrap();
            assert_eq!(installed.file_name().unwrap(), "noterust-swap-test.exe");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let copy = dir.path().join("noterust-swap-test.exe");
        fs::write(dir.path().join("test-only"), b"").unwrap();
        let size = fs::copy(exe, &copy).unwrap();
        let status = std::process::Command::new(&copy)
            .args(["--exact", "update::tests::replace_running_copy"])
            .status()
            .unwrap();
        assert!(status.success());
        assert_eq!(fs::metadata(copy).unwrap().len(), size + 11);
    }
    #[test]
    #[ignore = "requires GitHub access"]
    fn github_check() {
        check().unwrap();
    }
}
