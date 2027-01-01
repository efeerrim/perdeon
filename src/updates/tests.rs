use super::*;
use github::Client;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::io::{Seek, Write};
use tempfile::{NamedTempFile, TempDir};

const ARTIFACT: &[u8] = b"the release";
// Public test vector only. The disposable private key was destroyed after signing.
const PUBLIC: &str = "RWQe7jCHMfjxETPkDTl6G09cBZUDCweMlFxXbDy/s+hP0BxFYg4kkAzy";
const SIGNATURE: &str = "untrusted comment: signature from minisign secret key
RUQe7jCHMfjxEfhNX+gWDxMiJVWM4+elb+TuhVplP41rqUcX5D5dY9IuPo1GSj7fwsWadQo0SPaiH1dRj/Vrs6TOXahIOiaPCQE=
trusted comment: perdeon v0.4.0-beta.10
YFd0oPYngjHuGmtT3bzMt6KpZnmymVEPd7GtyAdmnpRUD+IUQbOvwxRERMb5blHnnx6vXfgw1dOecSg2v0n5CQ==
";
const NAME: &str = "perdeon-0.4.0-beta.10-linux-x86_64.tar.gz";
const TAG: &str = "v0.4.0-beta.10";
const BASE: &str = "https://github.com/efeerrim/perdeon/releases";

fn fixture() -> (TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store {
        public_key: Some(PUBLIC),
        dir: dir.path().join("updates"),
        current: Version::parse("0.4.0-beta.2").unwrap(),
        channel: Channel::Linux,
    };
    (dir, store)
}

fn digest(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

fn body(url: &str, bad_manifest: bool) -> Vec<u8> {
    let checksum = if bad_manifest {
        digest(b"tampered")
    } else {
        digest(ARTIFACT)
    };
    let manifest = format!("{checksum}  {NAME}\n");
    if url.ends_with("/SHA256SUMS.txt.minisig") {
        return SIGNATURE.as_bytes().to_vec();
    }
    if url.ends_with("/SHA256SUMS.txt") {
        return manifest.into_bytes();
    }
    if url.ends_with(NAME) {
        return ARTIFACT.to_vec();
    }
    assert_eq!(
        url,
        "https://api.github.com/repos/efeerrim/perdeon/releases"
    );
    let asset = |name: &str, bytes: &[u8]| {
        json!({"name":name, "size":bytes.len(),
        "state":"uploaded","digest": format!("sha256:{}",digest(bytes)),
        "browser_download_url":format!("{BASE}/download/{TAG}/{name}")})
    };
    let entry = |tag: &str, draft: bool| {
        json!({"tag_name":tag, "draft":draft, "prerelease":true,
        "html_url":format!("{BASE}/tag/{tag}"),"body":"Test\n\u{202e}notes",
        "assets":[asset(NAME, ARTIFACT),asset("SHA256SUMS.txt",manifest.as_bytes()),
        asset("SHA256SUMS.txt.minisig", SIGNATURE.as_bytes())]})
    };
    serde_json::to_vec(&json!([
        entry("v0.4.0-beta.11", true),
        entry(TAG, false),
        entry("v0.4.0-beta.9", false),
        entry("v1.0.0/../../path", false)
    ]))
    .unwrap()
}

fn serve(file: &mut NamedTempFile, data: &[u8], limit: u64) -> Result<()> {
    assert!(data.len() as u64 <= limit);
    file.write_all(data)?;
    file.rewind()?;
    Ok(())
}

const COMPLETE: Client = Client(|url, file, limit| serve(file, &body(url, false), limit));
const OFFLINE: Client = Client(|_, _, _| panic!("No network was authorized"));

#[test]
fn no_network_until_opt_in_and_daily_checks_are_locked_across_processes() {
    let (_dir, store) = fixture();
    assert!(store.preferences().is_none());
    store.check(Action::Automatic, 100, &OFFLINE).unwrap();
    assert!(!store.dir.exists());
    store
        .choose(Preferences {
            auto_check: true,
            auto_download: false,
        })
        .unwrap();
    store.check(Action::Automatic, 100, &COMPLETE).unwrap();
    store.check(Action::Automatic, 101, &OFFLINE).unwrap();
    let lock = File::open(store.dir.join("check.lock")).unwrap();
    FileExt::try_lock_exclusive(&lock).unwrap();
    assert!(matches!(
        store.check(Action::Check, 102, &OFFLINE),
        Err(Failure::Busy)
    ));
    drop(lock);
    let status = store
        .check(Action::Automatic, 100 + 24 * HOUR, &COMPLETE)
        .unwrap();
    let release = status.available.unwrap();
    assert_eq!(release.tag, TAG);
    assert_eq!(release.notes, "Test\nnotes");
    assert!(!release.ready());
    assert!(!store.dir.join(NAME).exists());
}

#[test]
fn separate_choices_and_an_explicit_download_recheck_the_selected_version() {
    let (_dir, store) = fixture();
    store
        .choose(Preferences {
            auto_check: false,
            auto_download: true,
        })
        .unwrap();
    store.check(Action::Automatic, 100, &OFFLINE).unwrap();
    let release = store
        .check(Action::Check, 102, &COMPLETE)
        .unwrap()
        .available
        .unwrap();
    assert!(release.ready());
    assert_eq!(store.verified_directory(&release).unwrap(), store.dir);
    fs::write(store.dir.join(NAME), b"the releasE").unwrap();
    assert_eq!(
        store.verified_directory(&release),
        Err(Failure::Verification)
    );
    assert!(!store.status().available.unwrap().ready());
    assert_eq!(store.status().failure, Some(Failure::Verification));
    fs::remove_file(store.dir.join(NAME)).unwrap();
    store.choose(Preferences::default()).unwrap();
    store
        .check(
            Action::Download("v0.4.0-beta.9".to_string()),
            103,
            &COMPLETE,
        )
        .unwrap();
    assert!(!store.dir.join(NAME).exists());
    store
        .check(Action::Download(TAG.into()), 104, &COMPLETE)
        .unwrap();
    assert_eq!(fs::read(store.dir.join(NAME)).unwrap(), ARTIFACT);
}

#[test]
fn automatic_download_is_verified_and_managed_installs_only_see_metadata() {
    for channel in [Channel::Managed, Channel::Unsupported, Channel::Linux] {
        let (_dir, mut store) = fixture();
        store.channel = channel;
        store
            .choose(Preferences {
                auto_check: true,
                auto_download: true,
            })
            .unwrap();
        assert_eq!(store.preferences().unwrap().auto_download, channel.direct());
        let client = Client(|url, file, limit| {
            assert!(url.ends_with("/releases"));
            serve(file, &body(url, false), limit)
        });
        let result = store
            .check(
                Action::Automatic,
                100,
                if channel.direct() { &COMPLETE } else { &client },
            )
            .unwrap();
        assert_eq!(result.available.unwrap().ready(), channel.direct());
        assert_eq!(store.dir.join(NAME).exists(), channel.direct());
        if !channel.direct() {
            store
                .check(Action::Download(TAG.to_owned()), 101, &client)
                .unwrap();
        }
    }
}

#[test]
fn tampering_and_interrupted_transfers_never_leave_an_installable_file() {
    let clients = [
        Client(|url, file, limit| {
            serve(
                file,
                if url.ends_with(NAME) {
                    b"the releasE".to_vec()
                } else {
                    body(url, false)
                }
                .as_slice(),
                limit,
            )
        }),
        Client(|url, file, limit| serve(file, &body(url, true), limit)),
        Client(|url, file, limit| {
            let mut data = body(url, false);
            if url.ends_with("SHA256SUMS.txt") {
                data.pop();
            }
            serve(file, &data, limit)
        }),
        Client(|url, file, limit| {
            let mut data = body(url, false);
            if url.ends_with("releases") {
                let mut entries: serde_json::Value = serde_json::from_slice(&data).unwrap();
                entries[1]["assets"][0]["browser_download_url"] = json!("https://example.org/");
                data = serde_json::to_vec(&entries).unwrap();
            }
            serve(file, &data, limit)
        }),
    ];
    for client in clients {
        let (_dir, store) = fixture();
        let state = store
            .check(Action::Download(TAG.into()), 100, &client)
            .unwrap();
        assert_eq!(state.failure, Some(Failure::Verification));
        assert!(!state.available.unwrap().ready());
        assert!(!store.dir.join(NAME).exists());
        assert!(fs::read_dir(&store.dir)
            .unwrap()
            .flatten()
            .all(|e| matches!(e.file_name().to_str(), Some("status.json" | "check.lock"))));
    }
}

#[test]
fn signatures_bind_the_release_filename_and_version_even_after_restart() {
    let (_dir, mut store) = fixture();
    let status = store
        .check(Action::Download(TAG.into()), 100, &COMPLETE)
        .unwrap();
    let release = status.available.as_ref().unwrap();
    let package = release.ready.as_ref().unwrap();
    let v = Version::parse("0.4.0-beta.10").unwrap();
    assert!(package
        .authenticate(Some(PUBLIC), &Version::new(1, 0, 0), NAME)
        .is_err());
    assert!(package.authenticate(Some(PUBLIC), &v, "other.zip").is_err());
    for key in [
        None,
        Some("RWQe7jCHMfjxETPkDTl6G09cBZUDCweMlFxXbDy/s+hP0BxFYg4kkAzz"),
    ] {
        store.public_key = key;
        assert_eq!(store.status().failure, Some(Failure::Verification));
        assert!(!store.status().available.unwrap().ready());
    }
    store.public_key = Some(PUBLIC);
    for remove in [false, true] {
        let mut cached = status.clone();
        let forged = cached.available.as_mut().unwrap().ready.as_mut().unwrap();
        if remove {
            forged.proof = None;
        } else {
            forged.proof.as_mut().unwrap().signature = SIGNATURE.replace("RUQe", "RUQf");
        }
        store.write(STATUS, &cached).unwrap();
        assert_eq!(store.status().failure, Some(Failure::Verification));
        assert_eq!(
            store.verified_directory(cached.available.as_ref().unwrap()),
            Err(Failure::Verification)
        );
    }
}

#[test]
fn missing_anchor_or_signature_stops_before_package_transfer() {
    let no_signature = Client(|url, file, limit| {
        assert!(url.ends_with("/releases"));
        let mut feed: serde_json::Value = serde_json::from_slice(&body(url, false)).unwrap();
        feed[1]["assets"].as_array_mut().unwrap().pop();
        serve(file, &serde_json::to_vec(&feed).unwrap(), limit)
    });
    let only_feed = Client(|url, file, limit| {
        assert!(url.ends_with("/releases"));
        serve(file, &body(url, false), limit)
    });
    for (key, client) in [(Some(PUBLIC), no_signature), (None, only_feed)] {
        let (_dir, mut store) = fixture();
        store.public_key = key;
        let state = store
            .check(Action::Download(TAG.into()), 1, &client)
            .unwrap();
        assert_eq!(state.failure, Some(Failure::Verification));
        assert!(!store.dir.join(NAME).exists());
    }
}

#[test]
fn offline_failure_preserves_the_last_success_and_backs_off() {
    let (_dir, store) = fixture();
    store
        .choose(Preferences {
            auto_check: true,
            auto_download: false,
        })
        .unwrap();
    store.check(Action::Check, 100, &COMPLETE).unwrap();
    let status = store
        .check(Action::Check, 200, &Client(|_, _, _| Err(Failure::Network)))
        .unwrap();
    assert_eq!(status.last_check, Some(100));
    assert_eq!(status.failure, Some(Failure::Network));
    assert!(status.available.is_some());
    store.check(Action::Automatic, 201, &OFFLINE).unwrap();
    assert!(status.due(200 + HOUR));
}

#[test]
fn no_downgrades_unwanted_betas_or_offsite_redirects() {
    let (_dir, mut store) = fixture();
    store.current = Version::parse("0.3.0").unwrap();
    assert!(store
        .check(Action::Check, 1, &COMPLETE)
        .unwrap()
        .available
        .is_none());
    for tag in [
        "v0.3.0",
        "v0.2.0",
        "v0.3.0+build",
        "v2.0.0-beta.1",
        "v1.0.2/../x",
    ] {
        assert!(github::version(tag, &store.current).is_none());
    }
    assert!(github::version("v0.4.0", &store.current).is_some());
    assert!(github::trusted_redirect(
        "https://release-assets.githubusercontent.com/download?sig=ok"
    ));
    for bad in [
        "http://objects.githubusercontent.com/",
        "file:///tmp/x",
        "https://release-assets.githubusercontent.com.evil.example/a",
        "https://objects.githubusercontent.com@localhost/",
        "https://objects.githubusercontent.com/\n",
    ] {
        assert!(!github::trusted_redirect(bad));
    }
}

#[test]
#[ignore = "requires signed local release assets and a build-time public key"]
fn verify_signed_release_assets() {
    let dir = PathBuf::from(std::env::var_os("PERDEON_SIGNED_TEST_DIR").unwrap());
    let version = Version::parse(env!("CARGO_PKG_VERSION")).unwrap();
    let name = Channel::Linux.filename(&version).unwrap();
    let sums = fs::read_to_string(dir.join("SHA256SUMS.txt")).unwrap();
    let signature = fs::read_to_string(dir.join("SHA256SUMS.txt.minisig")).unwrap();
    let path = dir.join(&name);
    let data = fs::read(&path).unwrap();
    let package = Package {
        digest: digest(&data),
        size: data.len() as u64,
        proof: Some(SignedManifest { sums, signature }),
    };
    package
        .authenticate(Store::local().public_key, &version, &name)
        .unwrap();
    github::verify(&path, &package).unwrap();
    assert!(package.authenticate(Some(PUBLIC), &version, &name).is_err());
}

#[test]
#[ignore = "uses the public GitHub Releases API, checks that the unsigned legacy release is refused"]
fn verify_official_public_release() {
    let (_dir, mut store) = fixture();
    store.current = Version::parse("0.3.0-beta.1").unwrap();
    store
        .choose(Preferences {
            auto_check: true,
            auto_download: true,
        })
        .unwrap();
    let state = store.run(Action::Automatic).unwrap();
    assert_eq!(state.failure, Some(Failure::Verification));
    let release = state.available.unwrap();
    assert!(!release.ready());
    println!("Refused unsigned or untrusted {}", release.tag);
}
