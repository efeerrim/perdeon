//! GitHub provides metadata. Only the developer's build-time public key authorizes a package.
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;
use std::process::Stdio;

use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tempfile::NamedTempFile;

use super::{Channel, Failure, Package, Release, Result};

const REPO: &str = "https://github.com/efeerrim/perdeon/releases";
const FEED: &str = "https://api.github.com/repos/efeerrim/perdeon/releases";
const FEED_LIMIT: u64 = 4 * 1024 * 1024;
const MANIFEST: &str = "SHA256SUMS.txt";
const SIGNATURE: &str = "SHA256SUMS.txt.minisig";
const MAX_MANIFEST: u64 = 128 * 1024;
const MAX_SIGNATURE: u64 = 4096;
const MAX_PACKAGE: u64 = 256 * 1024 * 1024;

#[derive(Deserialize)]
struct Entry {
    tag_name: String,
    html_url: String,
    draft: bool,
    prerelease: bool,
    body: Option<String>,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    digest: Option<String>,
    size: u64,
    state: String,
}

impl Asset {
    fn validate(&self, version: &Version, name: &str, limit: u64) -> Result<Package> {
        let digest = self
            .digest
            .as_deref()
            .and_then(|d| d.strip_prefix("sha256:"))
            .ok_or(Failure::Verification)?;
        if self.state != "uploaded"
            || self.name != name
            || self.size == 0
            || self.size > limit
            || self.browser_download_url != asset_url(version, name)
            || digest.len() != 64
            || !digest.bytes().all(|c| c.is_ascii_hexdigit())
        {
            return Err(Failure::Verification);
        }
        Ok(Package {
            digest: digest.to_ascii_lowercase(),
            size: self.size,
            proof: None,
        })
    }
}

fn asset_url(version: &Version, name: &str) -> String {
    format!("{REPO}/download/v{version}/{name}")
}

pub(super) fn version(tag: &str, current: &Version) -> Option<Version> {
    let v = Version::parse(tag.strip_prefix('v')?).ok()?;
    (tag.len() < 80
        && v.build.is_empty()
        && v > *current
        && (!current.pre.is_empty() || v.pre.is_empty()))
    .then_some(v)
}

pub(super) fn trusted_redirect(url: &str) -> bool {
    [
        "https://release-assets.githubusercontent.com/",
        "https://objects.githubusercontent.com/",
    ]
    .iter()
    .any(|prefix| url.starts_with(prefix))
        && url.len() < 8192
        && url.bytes().all(|c| c.is_ascii_graphic() && c != b'\\')
}

// System curl uses the platform trust store. Disable user config, URL globbing and automatic
// redirects. In particular a renamed or transferred repository must fail closed.
fn fetch(url: &str, file: &mut NamedTempFile, limit: u64) -> Result<()> {
    #[cfg(target_os = "windows")]
    let curl = std::path::PathBuf::from(std::env::var_os("SystemRoot").ok_or(Failure::NoClient)?)
        .join(r"System32\curl.exe");
    #[cfg(not(target_os = "windows"))]
    let curl = Path::new("/usr/bin/curl");

    let mut next = url.to_owned();
    for hop in 0..=1 {
        file.as_file_mut().set_len(0)?;
        file.rewind()?;
        // The parent owns the partial file. An interrupted application closes
        // the pipe and a child cannot continue writing an unchecked download.
        let mut metadata = tempfile::tempfile_in(file.path().parent().ok_or(Failure::Storage)?)?;
        let mut child = crate::service::quiet_command(curl.as_os_str())
            .args([
                "--disable",
                "--silent",
                "--fail",
                "--globoff",
                "--proto",
                "=https",
                "--tlsv1.2",
                "--connect-timeout",
                "8",
                "--max-time",
                if limit > FEED_LIMIT { "180" } else { "25" },
                "--max-filesize",
                &limit.to_string(),
                "--user-agent",
                "Perdeon",
                "--write-out",
                "%{stderr}%{http_code}\n%{redirect_url}",
            ])
            .arg("--url")
            .arg(&next)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(metadata.try_clone()?)
            .spawn()
            .map_err(|_| Failure::NoClient)?;
        let _download = match crate::triggers::HelperPid::register(child.id()) {
            Ok(pid) => pid,
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(Failure::Storage);
            }
        };
        let mut body = child.stdout.take().ok_or(Failure::Network)?.take(limit + 1);
        let copied = std::io::copy(&mut body, file.as_file_mut());
        drop(body);
        if !matches!(copied, Ok(n) if n <= limit) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(if copied.is_err() {
                Failure::Storage
            } else {
                Failure::Verification
            });
        }
        if !child.wait().map_err(|_| Failure::Network)?.success() {
            return Err(Failure::Network);
        }
        metadata.rewind()?;
        let mut status = String::new();
        metadata.take(8196).read_to_string(&mut status)?;
        match status.split_once('\n') {
            Some(("200", "")) if file.as_file().metadata()?.len() <= limit => {
                file.seek(SeekFrom::Start(0))?;
                return Ok(());
            }
            Some(("302" | "307", redirect))
                if url != FEED && hop == 0 && trusted_redirect(redirect) =>
            {
                next = redirect.to_owned();
            }
            _ => return Err(Failure::Verification),
        }
    }
    Err(Failure::Verification)
}

type Fetch = fn(&str, &mut NamedTempFile, u64) -> Result<()>;

pub(super) struct Client(pub(super) Fetch);

pub(super) const GITHUB: Client = Client(fetch);

pub(super) struct Candidate {
    pub release: Release,
    package: Result<(Package, Package, Package)>,
}

impl Package {
    pub(super) fn authenticate(
        &self,
        public_key: Option<&str>,
        v: &Version,
        name: &str,
    ) -> Result<()> {
        use minisign_verify::{PublicKey, Signature};
        let proof = self.proof.as_ref().ok_or(Failure::Verification)?;
        if proof.sums.len() > MAX_MANIFEST as usize
            || proof.signature.len() > MAX_SIGNATURE as usize
        {
            return Err(Failure::Verification);
        }
        let key = PublicKey::from_base64(public_key.ok_or(Failure::Verification)?)
            .map_err(|_| Failure::Verification)?;
        let signature = Signature::decode(&proof.signature).map_err(|_| Failure::Verification)?;
        key.verify(proof.sums.as_bytes(), &signature, false)
            .map_err(|_| Failure::Verification)?;
        if signature.trusted_comment() != format!("perdeon v{v}") {
            return Err(Failure::Verification);
        }
        let mut lines = proof.sums.lines().filter_map(|line| {
            let (digest, path) = line.split_once(char::is_whitespace)?;
            (path.trim_start().trim_start_matches('*') == name).then_some(digest)
        });
        if lines.next() != Some(self.digest.as_str()) || lines.next().is_some() {
            return Err(Failure::Verification);
        }
        Ok(())
    }
}

impl Client {
    pub fn check(
        &self,
        dir: &Path,
        current: &Version,
        channel: Channel,
    ) -> Result<Option<Candidate>> {
        let mut file = NamedTempFile::new_in(dir)?;
        (self.0)(FEED, &mut file, FEED_LIMIT)?;
        let entries: Vec<Entry> =
            serde_json::from_reader(BufReader::new(&file)).map_err(|_| Failure::Verification)?;
        let Some((v, entry)) = entries
            .into_iter()
            .filter_map(|entry| {
                let v = version(&entry.tag_name, current)?;
                (!entry.draft
                    && (!entry.prerelease || !current.pre.is_empty())
                    && entry.html_url == format!("{REPO}/tag/v{v}"))
                .then_some((v, entry))
            })
            .max_by(|a, b| a.0.cmp(&b.0))
        else {
            return Ok(None);
        };
        let asset = |name: &str, limit| {
            let mut matching = entry.assets.iter().filter(|a| a.name == name);
            let one = matching.next().ok_or(Failure::Unavailable)?;
            if matching.next().is_some() {
                return Err(Failure::Verification);
            }
            one.validate(&v, name, limit)
        };
        let package = channel
            .filename(&v)
            .ok_or(Failure::Unavailable)
            .and_then(|name| {
                Ok((
                    asset(&name, MAX_PACKAGE)?,
                    asset(MANIFEST, MAX_MANIFEST)?,
                    asset(SIGNATURE, MAX_SIGNATURE).map_err(|_| Failure::Verification)?,
                ))
            });
        // Render as inert, bounded plain text. Remove bidi overrides and controls.
        let notes = entry
            .body
            .unwrap_or_default()
            .chars()
            .filter(|&c| {
                (c == '\n' || !c.is_control())
                    && !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
            })
            .take(32_768)
            .collect();
        Ok(Some(Candidate {
            release: Release {
                tag: entry.tag_name,
                notes,
                ready: None,
            },
            package,
        }))
    }

    pub fn download(
        &self,
        dir: &Path,
        candidate: &Candidate,
        name: &str,
        v: &Version,
        requested: bool,
        public_key: Option<&str>,
    ) -> Result<Package> {
        let (package, manifest, detached) = candidate.package.as_ref().map_err(|e| *e)?;
        let mut package = package.clone();
        if public_key.is_none() {
            return Err(Failure::Verification);
        }
        let checked = |filename, expected: &Package| {
            let mut tmp = tempfile::Builder::new()
                .prefix(".perdeon-")
                .suffix(".part")
                .tempfile_in(dir)?;
            (self.0)(&asset_url(v, filename), &mut tmp, expected.size)?;
            verify(tmp.path(), expected)?;
            Ok::<_, Failure>(tmp)
        };
        let mut manifest_file = checked(MANIFEST, manifest)?;
        let mut sums = String::new();
        manifest_file.read_to_string(&mut sums)?;
        let mut signature = String::new();
        checked(SIGNATURE, detached)?.read_to_string(&mut signature)?;
        package.proof = Some(super::SignedManifest { sums, signature });
        package.authenticate(public_key, v, name)?;
        let path = dir.join(name);
        if verify(&path, &package).is_err() {
            if !requested {
                return Err(Failure::Verification);
            }
            let tmp = checked(name, &package)?;
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            mark_origin(tmp.path())?;
            tmp.as_file().sync_all()?;
            tmp.persist(&path).map_err(|_| Failure::Storage)?;
        }
        Ok(package)
    }
}

// Keep the OS's normal warnings for Internet downloads, including archives.
#[cfg(target_os = "windows")]
fn mark_origin(path: &Path) -> Result<()> {
    let mut zone = path.as_os_str().to_owned();
    zone.push(":Zone.Identifier");
    std::fs::write(zone, "[ZoneTransfer]\r\nZoneId=3\r\n")?;
    Ok(())
}

#[cfg(target_os = "macos")]
fn mark_origin(path: &Path) -> Result<()> {
    let now = std::time::UNIX_EPOCH
        .elapsed()
        .unwrap_or_default()
        .as_secs();
    let result = crate::service::quiet_command("/usr/bin/xattr")
        .args([
            "-w",
            "com.apple.quarantine",
            &format!("0081;{now:x};Perdeon;"),
        ])
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    result.success().then_some(()).ok_or(Failure::Storage)
}

pub(super) fn verify(path: &Path, package: &Package) -> Result<()> {
    let meta = path.symlink_metadata()?;
    if !meta.is_file() || meta.len() != package.size || package.size > MAX_PACKAGE {
        return Err(Failure::Verification);
    }
    let file = std::fs::File::open(path)?;
    let mut hash = Sha256::new();
    let count = std::io::copy(&mut file.take(package.size + 1), &mut hash)?;
    if count != package.size || format!("{:x}", hash.finalize()) != package.digest {
        return Err(Failure::Verification);
    }
    Ok(())
}
