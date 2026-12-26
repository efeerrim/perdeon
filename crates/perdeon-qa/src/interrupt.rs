//! Turns Ctrl+C, terminal close and termination requests into a flag the stages poll.
//!
//! The process never dies on the first signal: it first puts the displays back. Tokio is used only
//! for its safe, cross-platform signal handlers.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use anyhow::{Context, Result};

static REQUESTED: AtomicBool = AtomicBool::new(false);

pub fn requested() -> bool {
    REQUESTED.load(Ordering::SeqCst)
}

/// Starts the listener and returns once the handlers are installed.
pub fn install() -> Result<()> {
    let (ready_tx, ready_rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("interrupt".into())
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build();
            match runtime {
                Ok(rt) => rt.block_on(listen(&ready_tx)),
                Err(err) => {
                    let _ = ready_tx.send(Err(err));
                }
            }
        })
        .context("start interrupt listener")?;
    ready_rx
        .recv_timeout(Duration::from_secs(5))
        .context("interrupt listener did not start")?
        .context("install signal handlers")
}

#[cfg(unix)]
async fn listen(ready: &mpsc::Sender<std::io::Result<()>>) {
    use tokio::signal::unix::{signal, SignalKind};
    let handlers = (|| {
        Ok((
            signal(SignalKind::interrupt())?,
            signal(SignalKind::terminate())?,
            signal(SignalKind::hangup())?,
        ))
    })();
    let (mut int, mut term, mut hup) = match handlers {
        Ok(h) => h,
        Err(err) => {
            let _ = ready.send(Err(err));
            return;
        }
    };
    let _ = ready.send(Ok(()));
    loop {
        tokio::select! {
            _ = int.recv() => {}
            _ = term.recv() => {}
            _ = hup.recv() => {}
        }
        REQUESTED.store(true, Ordering::SeqCst);
    }
}

#[cfg(windows)]
async fn listen(ready: &mpsc::Sender<std::io::Result<()>>) {
    use tokio::signal::windows::{ctrl_break, ctrl_c, ctrl_close, ctrl_shutdown};
    let handlers = (|| Ok((ctrl_c()?, ctrl_break()?, ctrl_close()?, ctrl_shutdown()?)))();
    let (mut c, mut brk, mut close, mut shutdown) = match handlers {
        Ok(h) => h,
        Err(err) => {
            let _ = ready.send(Err(err));
            return;
        }
    };
    let _ = ready.send(Ok(()));
    loop {
        tokio::select! {
            _ = c.recv() => {}
            _ = brk.recv() => {}
            _ = close.recv() => {}
            _ = shutdown.recv() => {}
        }
        REQUESTED.store(true, Ordering::SeqCst);
    }
}
