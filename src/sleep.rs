use std::time::Duration;

use futures_util::StreamExt;
use tokio::sync::{mpsc, oneshot, watch};
use tracing::{debug, info, warn};
use zbus::zvariant::OwnedFd;
use zbus::Connection;

/// Sistem uyku/uyanma ve ekran kilidi yaşam döngüsü olayları.
#[derive(Debug)]
pub enum SleepEvent {
    /// Sistem uyku moduna geçmek üzere (`systemd-logind` delay inhibitor tutuluyor).
    /// Daemon poster moduna geçip `ack` gönderdiğinde kilit bırakılır ve uyku başlar.
    GoingToSleep { ack: oneshot::Sender<()> },
    /// Sistem uykudan uyandı; HDMI el sıkışması ve XFixes bariyerleri kademeli olarak tazelenir.
    WokeUp,
    /// Masaüstü ekran kilidi açıldı; poster katmanı ve fare hapsi idempotent doğrulanır.
    ScreenUnlocked,
}

#[zbus::proxy(
    interface = "org.freedesktop.login1.Manager",
    default_service = "org.freedesktop.login1",
    default_path = "/org/freedesktop/login1"
)]
trait Login1Manager {
    fn inhibit(&self, what: &str, who: &str, why: &str, mode: &str) -> zbus::Result<OwnedFd>;

    #[zbus(signal)]
    fn prepare_for_sleep(&self, start: bool) -> zbus::Result<()>;
}

mod cinnamon_ss {
    #[zbus::proxy(
        interface = "org.cinnamon.ScreenSaver",
        default_service = "org.cinnamon.ScreenSaver",
        default_path = "/org/cinnamon/ScreenSaver"
    )]
    pub trait CinnamonScreenSaver {
        #[zbus(signal)]
        fn active_changed(&self, active: bool) -> zbus::Result<()>;
    }
}

mod fdo_ss {
    #[zbus::proxy(
        interface = "org.freedesktop.ScreenSaver",
        default_service = "org.freedesktop.ScreenSaver",
        default_path = "/org/freedesktop/ScreenSaver"
    )]
    pub trait FreedesktopScreenSaver {
        #[zbus(signal)]
        fn active_changed(&self, active: bool) -> zbus::Result<()>;
    }
}

mod gnome_ss {
    #[zbus::proxy(
        interface = "org.gnome.ScreenSaver",
        default_service = "org.gnome.ScreenSaver",
        default_path = "/org/gnome/ScreenSaver"
    )]
    pub trait GnomeScreenSaver {
        #[zbus(signal)]
        fn active_changed(&self, active: bool) -> zbus::Result<()>;
    }
}

/// Starts `systemd-logind` sleep/wake (system bus, runs even without session D-Bus!) and session
/// screen-lock watchers (Cinnamon, Freedesktop, and GNOME ScreenSaver).
///
/// The `systemd-logind` sleep delay inhibitor is held **conditionally**: ONLY while
/// `*poster_on_sleep_rx.borrow() == true`. Toggling `poster_on_sleep` via live reload immediately
/// acquires or releases the delay inhibitor FD!
pub fn spawn_sleep_watchers(
    tx: mpsc::Sender<SleepEvent>,
    session_conn: Option<Connection>,
    poster_on_sleep_rx: watch::Receiver<bool>,
) {
    // 1. systemd-logind PrepareForSleep + conditional delay inhibitor (system bus)
    let tx_logind = tx.clone();
    tokio::spawn(async move {
        if let Err(err) = run_logind_watcher(tx_logind, poster_on_sleep_rx).await {
            debug!(error = %err, "systemd-logind uyku izleyicisi başlatılamadı (saat sıçraması yedeği etkin)");
        }
    });

    let Some(session_conn) = session_conn else {
        return;
    };

    // 2. Cinnamon / Freedesktop / GNOME ScreenSaver ActiveChanged(false) -> kilit açılışında posteri teyit et
    let tx_cinnamon = tx.clone();
    let sess_c = session_conn.clone();
    tokio::spawn(async move {
        if let Ok(proxy) = cinnamon_ss::CinnamonScreenSaverProxy::new(&sess_c).await {
            if let Ok(mut stream) = proxy.receive_active_changed().await {
                while let Some(sig) = stream.next().await {
                    if let Ok(args) = sig.args() {
                        if !args.active
                            && tx_cinnamon.send(SleepEvent::ScreenUnlocked).await.is_err()
                        {
                            break;
                        }
                    }
                }
            }
        }
    });

    let tx_gnome = tx.clone();
    let sess_g = session_conn.clone();
    tokio::spawn(async move {
        if let Ok(proxy) = gnome_ss::GnomeScreenSaverProxy::new(&sess_g).await {
            if let Ok(mut stream) = proxy.receive_active_changed().await {
                while let Some(sig) = stream.next().await {
                    if let Ok(args) = sig.args() {
                        if !args.active && tx_gnome.send(SleepEvent::ScreenUnlocked).await.is_err()
                        {
                            break;
                        }
                    }
                }
            }
        }
    });

    tokio::spawn(async move {
        if let Ok(proxy) = fdo_ss::FreedesktopScreenSaverProxy::new(&session_conn).await {
            if let Ok(mut stream) = proxy.receive_active_changed().await {
                while let Some(sig) = stream.next().await {
                    if let Ok(args) = sig.args() {
                        if !args.active && tx.send(SleepEvent::ScreenUnlocked).await.is_err() {
                            break;
                        }
                    }
                }
            }
        }
    });
}

async fn acquire_delay_lock(proxy: &Login1ManagerProxy<'_>) -> Option<OwnedFd> {
    match proxy
        .inhibit(
            "sleep",
            "Perdeon",
            "Keep secondary display in poster mode across suspend",
            "delay",
        )
        .await
    {
        Ok(fd) => {
            debug!("systemd-logind uyku gecikme kilidi (delay inhibitor) alındı");
            Some(fd)
        }
        Err(err) => {
            debug!(error = %err, "logind delay inhibitor alınamadı");
            None
        }
    }
}

async fn run_logind_watcher(
    tx: mpsc::Sender<SleepEvent>,
    mut poster_on_sleep_rx: watch::Receiver<bool>,
) -> zbus::Result<()> {
    let sys_conn = Connection::system().await?;
    let proxy = Login1ManagerProxy::new(&sys_conn).await?;
    let mut stream = proxy.receive_prepare_for_sleep().await?;

    let mut inhibit_enabled = *poster_on_sleep_rx.borrow();
    let mut inhibitor = if inhibit_enabled {
        acquire_delay_lock(&proxy).await
    } else {
        None
    };

    info!(
        delay_inhibitor = inhibitor.is_some(),
        "systemd-logind uyku/uyanma izleyicisi etkin"
    );

    loop {
        tokio::select! {
            changed = poster_on_sleep_rx.changed() => {
                if changed.is_err() {
                    break;
                }
                inhibit_enabled = *poster_on_sleep_rx.borrow();
                if inhibit_enabled && inhibitor.is_none() {
                    inhibitor = acquire_delay_lock(&proxy).await;
                } else if !inhibit_enabled && inhibitor.is_some() {
                    drop(inhibitor.take());
                    debug!("poster_on_sleep=false; systemd-logind gecikme kilidi serbest bırakıldı");
                }
            }
            maybe_sig = stream.next() => {
                let Some(signal) = maybe_sig else {
                    break;
                };
                let Ok(args) = signal.args() else {
                    continue;
                };
                if args.start {
                    if inhibit_enabled {
                        info!("Sistem uykuya geçiyor (PrepareForSleep=true); poster modu doğrulanıyor");
                        let (ack_tx, ack_rx) = oneshot::channel();
                        if tx
                            .send(SleepEvent::GoingToSleep { ack: ack_tx })
                            .await
                            .is_err()
                        {
                            break;
                        }
                        if tokio::time::timeout(Duration::from_millis(3500), ack_rx)
                            .await
                            .is_err()
                        {
                            warn!("Uyku öncesi poster geçişi zaman aşımına uğradı; kilit serbest bırakılıyor");
                        }
                    }
                    drop(inhibitor.take());
                } else {
                    info!(
                        "Sistem uykudan uyandı (PrepareForSleep=false); poster ve fare hapsi tazeleniyor"
                    );
                    if inhibit_enabled {
                        inhibitor = acquire_delay_lock(&proxy).await;
                    }
                    if tx.send(SleepEvent::WokeUp).await.is_err() {
                        break;
                    }
                }
            }
        }
    }

    drop(inhibitor);
    Ok(())
}
