use semver::Version;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    io::{self, Read, Write},
    process::Command,
    sync::atomic::{AtomicU8, Ordering},
    time::Duration,
};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("GitHub request failed: {0}")]
    Http(#[from] ureq::Error),
    #[error("Invalid release: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Installer I/O failed: {0}")]
    Io(#[from] io::Error),
    #[error("Installer verification failed")]
    Integrity,
}

#[derive(Clone, Debug)]
pub struct Release {
    pub version: String,
    pub notes: String,
    url: String,
    size: u64,
    hash: String,
}

fn select(data: &Value, current: &str) -> Option<Release> {
    if data["draft"] != false || data["prerelease"] != false {
        return None;
    }
    let tag = data["tag_name"].as_str()?;
    let version = Version::parse(tag.strip_prefix('v').unwrap_or(tag)).ok()?;
    if !version.pre.is_empty()
        || !version
            .cmp_precedence(&Version::parse(current).ok()?)
            .is_gt()
    {
        return None;
    }
    let name = format!("Kuroclip-{version}-setup.exe");
    let asset = data["assets"]
        .as_array()?
        .iter()
        .find(|a| a["name"] == name)?;
    let size = asset["size"].as_u64()?;
    let hash = asset["digest"].as_str()?.strip_prefix("sha256:")?;
    if !(1..=512 * 1024 * 1024).contains(&size)
        || hash.len() != 64
        || !hash.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return None;
    }
    Some(Release {
        version: version.to_string(),
        notes: data["body"]
            .as_str()
            .unwrap_or_default()
            .chars()
            .take(4000)
            .collect(),
        url: format!("https://github.com/newrq/Kuroclip/releases/download/{tag}/{name}"),
        size,
        hash: hash.into(),
    })
}

fn get(url: &str, seconds: u64) -> Result<ureq::Body, Error> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .timeout_global(Some(Duration::from_secs(seconds)))
        .build()
        .into();
    Ok(agent
        .get(url)
        .header(
            "User-Agent",
            concat!("Kuroclip/", env!("CARGO_PKG_VERSION")),
        )
        .call()?
        .into_body())
}

pub fn latest() -> Result<Option<Release>, Error> {
    let mut body = get(
        "https://api.github.com/repos/newrq/Kuroclip/releases/latest",
        15,
    )?;
    let data = serde_json::from_reader(body.with_config().limit(2 * 1024 * 1024).reader())?;
    Ok(select(&data, env!("CARGO_PKG_VERSION")))
}

impl Release {
    fn verify_copy(
        &self,
        mut input: impl Read,
        mut file: impl Write,
        progress: &AtomicU8,
    ) -> Result<(), Error> {
        let mut hash = Sha256::new();
        let mut total = 0;
        let mut buf = [0; 65536];
        loop {
            let n = input.read(&mut buf)?;
            if n == 0 {
                break;
            }
            total += n as u64;
            if total > self.size {
                return Err(Error::Integrity);
            }
            file.write_all(&buf[..n])?;
            hash.update(&buf[..n]);
            progress.store((total * 100 / self.size).min(99) as u8, Ordering::Relaxed);
        }
        if total != self.size || !format!("{:x}", hash.finalize()).eq_ignore_ascii_case(&self.hash)
        {
            return Err(Error::Integrity);
        }
        file.flush()?;
        progress.store(100, Ordering::Relaxed);
        Ok(())
    }

    pub fn install(&self, progress: &AtomicU8) -> Result<(), Error> {
        let mut body = get(&self.url, 900)?;
        let temp = tempfile::Builder::new().prefix("Kuroclip-").tempdir()?;
        let path = temp
            .path()
            .join(format!("Kuroclip-{}-setup.exe", self.version));
        let file = std::fs::File::create_new(&path)?;
        self.verify_copy(body.as_reader(), file, progress)?;
        let dir = std::env::current_exe()?
            .parent()
            .ok_or(Error::Integrity)?
            .to_owned();
        let mut arg = std::ffi::OsString::from("/DIR=");
        arg.push(dir);
        Command::new(path)
            .current_dir(temp.path())
            .arg(arg)
            .arg("/KUROUPDATE=1")
            .spawn()?;
        let _ = temp.keep();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn release() -> Value {
        serde_json::json!({"tag_name":"v1.10.0","draft":false,"prerelease":false,"assets":[{"name":"Kuroclip-1.10.0-setup.exe","size":3,"digest":format!("sha256:{:x}",Sha256::digest(b"abc"))}]})
    }
    #[test]
    fn only_new_stable_installers() {
        let mut data = release();
        assert!(select(&data, "1.9.0").is_some());
        assert!(select(&data, "1.10.0").is_none());
        assert!(select(&data, "2.0.0").is_none());
        for field in ["draft", "prerelease"] {
            data[field] = true.into();
            assert!(select(&data, "1.0.0").is_none());
            data[field] = false.into();
        }
        data["assets"][0]["digest"] = Value::Null;
        assert!(select(&data, "1.0.0").is_none());
    }
    #[test]
    fn checks_size_and_digest() {
        let r = select(&release(), "1.0.0").unwrap();
        let progress = AtomicU8::new(0);
        for bytes in ["ab", "abd", "abcd"] {
            assert!(
                r.verify_copy(bytes.as_bytes(), io::sink(), &progress)
                    .is_err()
            );
        }
        let mut out = vec![];
        r.verify_copy(&b"abc"[..], &mut out, &progress).unwrap();
        assert_eq!(out, b"abc");
        assert_eq!(progress.load(Ordering::Relaxed), 100);
    }
}
