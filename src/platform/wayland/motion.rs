//! GNOME receives sealed, anonymous frame buffers. Pixels never enter D-Bus messages
//! or the disk cache. The Shell responds after consuming a frame, bounding backpressure.
use std::fs::File;
use std::io::{Seek, Write};
use std::sync::mpsc::{sync_channel, SyncSender, TrySendError};

use anyhow::{bail, Result};
use rustix::fs::{fcntl_add_seals, memfd_create, MemfdFlags, SealFlags};
use zbus::zvariant::Fd;

use super::compositors::curtain_proxy;
use crate::poster::ComposedPoster;

type Job = (Vec<String>, ComposedPoster);
pub(super) struct Frames(SyncSender<Job>);

impl Frames {
    pub fn new(conn: zbus::blocking::Connection) -> Result<Self> {
        let (tx, rx) = sync_channel::<Job>(1);
        std::thread::Builder::new()
            .name("gnome-motion".into())
            .spawn(move || {
                let run = || -> Result<()> {
                    let ext = curtain_proxy(&conn)?;
                    for (tokens, frame) in rx {
                        let file = sealed(frame.rgba())?;
                        let accepted: bool = ext.call(
                            "PresentFrame",
                            &(tokens, frame.width, frame.height, Fd::from(&file)),
                        )?;
                        if !accepted {
                            bail!("The GNOME Shell bridge rejected a video frame");
                        }
                    }
                    Ok(())
                };
                if let Err(err) = run() {
                    tracing::warn!(%err, "GNOME video stopped");
                }
            })?;
        Ok(Self(tx))
    }

    pub fn submit(&self, tokens: Vec<String>, frame: ComposedPoster) -> Result<()> {
        match self.0.try_send((tokens, frame)) {
            Ok(()) | Err(TrySendError::Full(_)) => Ok(()),
            Err(TrySendError::Disconnected(_)) => bail!("GNOME video bridge disconnected"),
        }
    }
}

fn sealed(bytes: &[u8]) -> Result<File> {
    let fd = memfd_create(
        "perdeon-frame",
        MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING,
    )?;
    let mut file = File::from(fd);
    file.write_all(bytes)?;
    file.rewind()?;
    fcntl_add_seals(
        &file,
        SealFlags::WRITE | SealFlags::GROW | SealFlags::SHRINK | SealFlags::SEAL,
    )?;
    Ok(file)
}

#[test]
fn frame_cannot_be_modified_after_handoff() {
    use std::io::Read;
    let mut file = sealed(b"pixels").unwrap();
    assert!(file.write_all(b"leak").is_err());
    assert!(file.set_len(0).is_err());
    let mut bytes = vec![];
    file.read_to_end(&mut bytes).unwrap();
    assert_eq!(bytes, b"pixels");
}
