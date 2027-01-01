//! The runner a phone connects to: an HTTP and WebSocket server inside the app, reachable over
//! the user's Tailscale network, that reads and drives the same core the webview does.
//!
//! It listens on loopback and on the Mac's Tailscale address, never on every interface, and
//! only while Settings has it on. Every request but pairing carries a paired device's token.
//! What a phone can ask for is the short list in [`server`]: nothing here changes settings,
//! repos or git.

pub mod commands;
mod devices;
mod server;
mod tailnet;

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use specta::Type;
use tokio::net::TcpListener;
use tokio::sync::{Notify, broadcast, oneshot, watch};

pub use devices::{Device, Devices, Paired};

use crate::error::{Error, Result};
use crate::feedback::{Change, NotificationPayload, ToastRaisedPayload, UserOutput};
use crate::power::{Power, PowerStatus};
use crate::settings::Settings;
use crate::state::AppState;
use crate::sync::lock;

pub const DEFAULT_PORT: u16 = 47600;
/// Ports below this need root.
pub const MIN_PORT: u16 = 1024;

/// How long a pairing code shown in Settings can be used.
const PAIRING_TTL_MS: i64 = 10 * 60 * 1000;

/// How often the listeners are checked against Settings and the Tailscale address, which comes
/// and goes with Tailscale itself.
const RECONCILE: Duration = Duration::from_secs(5);

/// Enough for a phone that reconnects to see a gap in the versions and refetch.
const FEED_CAP: usize = 64;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum RemoteState {
    #[default]
    Off,
    /// On, but Tailscale isn't connected, so no phone can reach it yet.
    WaitingForTailscale,
    Listening,
    /// On, but it couldn't listen; `error` says why.
    Failed,
}

/// What Settings and a paired phone see of the runner.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RemoteStatus {
    pub state: RemoteState,
    pub port: u16,
    /// The Mac's Tailscale address, which a phone connects to; `None` while Tailscale is down.
    pub address: Option<String>,
    pub error: Option<String>,
    pub devices: Vec<Device>,
    pub power: PowerStatus,
}

/// What the core tells the webview, sent on to every connected phone.
#[derive(Debug, Clone)]
pub enum Pushed {
    StateChanged { version: u64, change: Change },
    Toast(ToastRaisedPayload),
    Notification(NotificationPayload),
}

/// What the supervisor last managed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Listening {
    address: Option<Ipv4Addr>,
    error: Option<String>,
}

/// What the menu-bar item shows of the runner.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Shown {
    pub state: RemoteState,
    pub port: u16,
    pub address: Option<String>,
}

struct PairingCode {
    code: String,
    expires_at: i64,
}

/// What Settings shows for a phone to scan.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RemotePairing {
    /// `cormux://pair?host=…&port=…&code=…&name=…`, which the QR code holds.
    pub uri: String,
    /// The QR code, a row at a time; `true` is a dark module.
    pub qr: Vec<Vec<bool>>,
    /// Unix milliseconds.
    pub expires_at: i64,
}

struct Inner {
    feed: broadcast::Sender<Pushed>,
    devices: Devices,
    pairing: Mutex<Option<PairingCode>>,
    listening: Mutex<Listening>,
    enabled: AtomicBool,
    /// Moves when a connected phone may no longer be welcome: the runner went off, or a device
    /// was revoked.
    epoch: watch::Sender<u64>,
    shown: watch::Sender<Shown>,
    wake: Arc<Notify>,
    /// Told each time the runner comes on, so work that slows down while nobody could be
    /// looking (the branch watcher) speeds up at once.
    turned_on: Notify,
    power: Power,
    power_wake: Arc<Notify>,
    /// Supervisor passes made, for tests to count.
    #[cfg(test)]
    passes: std::sync::atomic::AtomicUsize,
}

#[derive(Clone)]
pub struct Remote(Arc<Inner>);

/// The webview's output, with everything also sent to connected phones.
struct Tee {
    webview: Arc<dyn UserOutput>,
    feed: broadcast::Sender<Pushed>,
}

impl UserOutput for Tee {
    fn state_changed(&self, version: u64, change: Change) {
        // No phone connected is the usual case, and not an error.
        let _ = self.feed.send(Pushed::StateChanged { version, change });
        self.webview.state_changed(version, change);
    }

    fn toast(&self, payload: ToastRaisedPayload) {
        let _ = self.feed.send(Pushed::Toast(payload.clone()));
        self.webview.toast(payload);
    }

    fn notification(&self, payload: NotificationPayload) {
        let _ = self.feed.send(Pushed::Notification(payload.clone()));
        self.webview.notification(payload);
    }

    fn dock_badge(&self, count: Option<i64>) {
        self.webview.dock_badge(count);
    }
}

/// This Mac's name, for the phone to show.
fn host_name() -> String {
    sysinfo::System::host_name()
        .map(|name| name.trim_end_matches(".local").to_string())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "Mac".into())
}

/// Keeps what a URI's query can't hold out of a value.
fn query_value(value: &str) -> String {
    value
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                (byte as char).to_string()
            }
            other => format!("%{other:02X}"),
        })
        .collect()
}

fn pairing_uri(address: Ipv4Addr, port: u16, code: &str, name: &str) -> String {
    format!(
        "cormux://pair?host={address}&port={port}&code={code}&name={}",
        query_value(name)
    )
}

fn qr_rows(text: &str) -> Result<Vec<Vec<bool>>> {
    let code = qrcode::QrCode::new(text.as_bytes())
        .map_err(|error| Error::Invalid(format!("drawing the pairing code: {error}")))?;
    let width = code.width();
    Ok(code
        .to_colors()
        .chunks(width)
        .map(|row| {
            row.iter()
                .map(|color| *color == qrcode::Color::Dark)
                .collect()
        })
        .collect())
}

impl Remote {
    pub fn new(devices: Devices) -> Self {
        Self(Arc::new(Inner {
            feed: broadcast::channel(FEED_CAP).0,
            devices,
            pairing: Mutex::default(),
            listening: Mutex::default(),
            enabled: AtomicBool::new(false),
            epoch: watch::Sender::new(0),
            shown: watch::Sender::new(Shown::default()),
            wake: Arc::default(),
            turned_on: Notify::new(),
            power: Power::default(),
            power_wake: Arc::default(),
            #[cfg(test)]
            passes: std::sync::atomic::AtomicUsize::new(0),
        }))
    }

    /// `webview`'s output, with each state change, toast and notification also sent to
    /// connected phones.
    pub fn tee(&self, webview: Arc<dyn UserOutput>) -> Arc<dyn UserOutput> {
        Arc::new(Tee {
            webview,
            feed: self.0.feed.clone(),
        })
    }

    fn feed(&self) -> broadcast::Receiver<Pushed> {
        self.0.feed.subscribe()
    }

    fn epoch(&self) -> watch::Receiver<u64> {
        self.0.epoch.subscribe()
    }

    /// The runner as the menu bar shows it, kept current by the supervisor.
    pub fn shown(&self) -> watch::Receiver<Shown> {
        self.0.shown.subscribe()
    }

    fn devices(&self) -> &Devices {
        &self.0.devices
    }

    /// Whether the runner is serving, so a phone may be looking.
    pub fn is_on(&self) -> bool {
        self.0.enabled.load(Ordering::SeqCst)
    }

    /// Whether a phone that connected earlier may stay connected.
    fn welcomes(&self, device_id: &str) -> bool {
        self.0.enabled.load(Ordering::SeqCst) && self.0.devices.is_paired(device_id)
    }

    /// Has the listeners and the keep-awake follow Settings now, not on their next pass.
    pub fn settings_changed(&self) {
        self.0.wake.notify_one();
        self.0.power_wake.notify_one();
    }

    pub fn status(&self, settings: &Settings) -> RemoteStatus {
        let listening = lock(&self.0.listening).clone();
        let state = if !settings.remote_enabled {
            RemoteState::Off
        } else if listening.error.is_some() {
            RemoteState::Failed
        } else if listening.address.is_none() {
            RemoteState::WaitingForTailscale
        } else {
            RemoteState::Listening
        };
        RemoteStatus {
            state,
            port: settings.remote_port,
            address: listening
                .address
                .filter(|_| settings.remote_enabled)
                .map(|address| address.to_string()),
            error: listening.error.filter(|_| settings.remote_enabled),
            devices: self.0.devices.list(),
            power: self.0.power.status(),
        }
    }

    /// Stores what the supervisor managed, and says whether what the user sees of it moved.
    /// Returns once the runner next comes on (at once if it came on since the last call).
    pub async fn turned_on(&self) {
        self.0.turned_on.notified().await;
    }

    /// Turns the runner on or off as the supervisor would, without binding anything.
    #[cfg(test)]
    pub(crate) fn set_on(&self, on: bool) {
        let listening = lock(&self.0.listening).clone();
        self.set_listening(on, listening);
    }

    fn set_listening(&self, enabled: bool, listening: Listening) -> bool {
        let was = self.0.enabled.swap(enabled, Ordering::SeqCst);
        if was && !enabled {
            self.0.epoch.send_modify(|epoch| *epoch += 1);
        }
        if !was && enabled {
            self.0.turned_on.notify_one();
        }
        let mut current = lock(&self.0.listening);
        let moved = *current != listening;
        *current = listening;
        moved
    }

    /// A fresh code for a phone to pair with, replacing any shown before.
    pub fn begin_pairing(&self, settings: &Settings, now: i64) -> Result<RemotePairing> {
        if !settings.remote_enabled {
            return Err(Error::Invalid(
                "Turn the runner on before pairing a phone.".into(),
            ));
        }
        let Some(address) = lock(&self.0.listening).address else {
            return Err(Error::Invalid(
                "Tailscale isn't connected on this Mac, so a phone couldn't reach it.".into(),
            ));
        };
        let code = devices::secret();
        let uri = pairing_uri(address, settings.remote_port, &code, &host_name());
        let qr = qr_rows(&uri)?;
        let expires_at = now + PAIRING_TTL_MS;
        *lock(&self.0.pairing) = Some(PairingCode { code, expires_at });
        Ok(RemotePairing {
            uri,
            qr,
            expires_at,
        })
    }

    /// Pairs the phone that scanned `code`. A code pairs one phone, once.
    pub fn pair(&self, code: &str, name: &str, now: i64) -> Result<Paired> {
        let mut pairing = lock(&self.0.pairing);
        let good = pairing
            .as_ref()
            .is_some_and(|shown| now < shown.expires_at && devices::same(&shown.code, code));
        if !good {
            return Err(Error::Invalid(
                "That pairing code isn't valid any more. Show a new one in Cormux's settings."
                    .into(),
            ));
        }
        let paired = self
            .0
            .devices
            .pair(name, now)
            .map_err(|error| Error::Io(format!("saving the paired device: {error}")))?;
        *pairing = None;
        Ok(paired)
    }

    /// Turns a paired phone away, closing its connection if it has one.
    pub fn revoke(&self, device_id: &str) -> Result<()> {
        self.0
            .devices
            .revoke(device_id)
            .map_err(|error| Error::Io(format!("saving the paired devices: {error}")))?;
        self.0.epoch.send_modify(|epoch| *epoch += 1);
        Ok(())
    }
}

/// A listener being served; dropping it stops it taking connections.
struct Bound {
    /// What was asked for.
    address: SocketAddr,
    /// The port it got, which differs from `address`'s only when that asked for any port.
    #[cfg_attr(not(test), allow(dead_code))]
    port: u16,
    serving: tokio::task::JoinHandle<()>,
    _stop: oneshot::Sender<()>,
}

async fn bind(address: SocketAddr, router: &axum::Router) -> std::io::Result<Bound> {
    let listener = TcpListener::bind(address).await?;
    let port = listener.local_addr()?.port();
    let (stop, stopped) = oneshot::channel::<()>();
    let router = router.clone();
    let serving = tokio::spawn(async move {
        let served = axum::serve(listener, router)
            .with_graceful_shutdown(async move {
                // Dropping the sender is the signal.
                let _ = stopped.await;
            })
            .await;
        if let Err(error) = served {
            log::warn!("remote runner on {address}: {error}");
        }
    });
    Ok(Bound {
        address,
        port,
        serving,
        _stop: stop,
    })
}

fn bind_error(address: SocketAddr, error: &std::io::Error) -> String {
    if error.kind() == std::io::ErrorKind::AddrInUse {
        format!(
            "Port {} is already in use. Pick another in Settings.",
            address.port()
        )
    } else {
        format!("Couldn't listen on {address}: {error}")
    }
}

/// Makes `slot` serve `want`, leaving it alone when it already does. An error is what the user
/// is told; the next pass tries again.
async fn reconcile(
    slot: &mut Option<Bound>,
    want: Option<SocketAddr>,
    router: &axum::Router,
) -> Option<String> {
    let serving = slot
        .as_ref()
        .is_some_and(|bound| Some(bound.address) == want && !bound.serving.is_finished());
    if serving {
        return None;
    }
    *slot = None;
    let address = want?;
    match bind(address, router).await {
        Ok(bound) => {
            *slot = Some(bound);
            None
        }
        Err(error) => Some(bind_error(address, &error)),
    }
}

async fn supervise(state: AppState) {
    let router = server::router(state.clone());
    let (mut loopback, mut tailnet) = (None, None);
    loop {
        #[cfg(test)]
        state.remote.0.passes.fetch_add(1, Ordering::SeqCst);
        let settings = Settings::load(&state.store);
        let enabled = settings.remote_enabled;
        let address = if enabled { tailnet::address() } else { None };
        let port = settings.remote_port;
        let on_loopback = enabled.then(|| SocketAddr::from((Ipv4Addr::LOCALHOST, port)));
        let on_tailnet = address.map(|address| SocketAddr::from((address, port)));
        let loopback_error = reconcile(&mut loopback, on_loopback, &router).await;
        let tailnet_error = reconcile(&mut tailnet, on_tailnet, &router).await;
        let listening = Listening {
            address,
            error: loopback_error.or(tailnet_error),
        };
        if state.remote.set_listening(enabled, listening) {
            state.out.changed();
        }
        let status = state.remote.status(&settings);
        let shown = Shown {
            state: status.state,
            port: status.port,
            address: status.address,
        };
        state.remote.0.shown.send_if_modified(|current| {
            let moved = *current != shown;
            *current = shown;
            moved
        });
        // Off, nothing can change until Settings does, which wakes this; on, the tailnet
        // address can come and go, so it's looked at again every few seconds.
        if !enabled {
            state.remote.0.wake.notified().await;
            continue;
        }
        tokio::select! {
            () = tokio::time::sleep(RECONCILE) => {}
            () = state.remote.0.wake.notified() => {}
        }
    }
}

/// Serves the runner whenever Settings has it on, and keeps the Mac awake for it, for the life
/// of the app.
pub fn start(state: &AppState) {
    let wanted = {
        let store = state.store.clone();
        move || {
            let settings = Settings::load(&store);
            crate::power::Wanted {
                watch: settings.remote_enabled,
                keep_awake: settings.remote_enabled && settings.remote_keep_awake,
                floor: settings.remote_battery_floor,
            }
        }
    };
    let changed = {
        let out = state.out.clone();
        move || out.changed()
    };
    crate::power::start(
        state.remote.0.power.clone(),
        state.remote.0.power_wake.clone(),
        wanted,
        changed,
    );
    tauri::async_runtime::spawn(supervise(state.clone()));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on() -> Settings {
        Settings {
            remote_enabled: true,
            ..Settings::default()
        }
    }

    fn listening(remote: &Remote) {
        remote.set_listening(
            true,
            Listening {
                address: Some(Ipv4Addr::new(100, 65, 0, 2)),
                error: None,
            },
        );
    }

    /// Bug: with the runner off, the supervisor still read Settings every 5 seconds. Off, it now
    /// waits for Settings to change.
    #[tokio::test(start_paused = true)]
    async fn the_supervisor_sleeps_while_the_runner_is_off() {
        let dir = tempfile::tempdir().unwrap();
        let (state, _recording) =
            AppState::recorded(crate::paths::DataDir::new(dir.path().to_path_buf()));
        let passes = |state: &AppState| state.remote.0.passes.load(Ordering::SeqCst);
        tokio::spawn(supervise(state.clone()));
        tokio::time::sleep(RECONCILE * 12).await;
        assert_eq!(passes(&state), 1);

        state.remote.settings_changed();
        tokio::time::sleep(Duration::from_millis(1)).await;
        assert_eq!(passes(&state), 2, "a settings change looks again at once");
    }

    #[test]
    fn the_status_says_why_a_phone_cant_connect() {
        let remote = Remote::new(Devices::in_memory());
        assert_eq!(remote.status(&Settings::default()).state, RemoteState::Off);
        assert_eq!(remote.status(&on()).state, RemoteState::WaitingForTailscale);

        listening(&remote);
        let status = remote.status(&on());
        assert_eq!(status.state, RemoteState::Listening);
        assert_eq!(status.address.as_deref(), Some("100.65.0.2"));

        remote.set_listening(
            true,
            Listening {
                address: Some(Ipv4Addr::new(100, 65, 0, 2)),
                error: Some("Port 47600 is already in use.".into()),
            },
        );
        assert_eq!(remote.status(&on()).state, RemoteState::Failed);
        // Off is off, whatever the last pass left behind.
        assert_eq!(remote.status(&Settings::default()).error, None);
    }

    #[test]
    fn a_pairing_code_pairs_one_phone_once() {
        let remote = Remote::new(Devices::in_memory());
        listening(&remote);
        let shown = remote.begin_pairing(&on(), 0).unwrap();
        let code = shown.uri.split("code=").nth(1).unwrap();
        let code = code.split('&').next().unwrap();
        assert!(
            shown
                .uri
                .starts_with("cormux://pair?host=100.65.0.2&port=47600&code=")
        );
        assert!(shown.qr.len() > 20 && shown.qr.iter().all(|row| row.len() == shown.qr.len()));

        assert!(remote.pair("not-the-code", "Phone", 1).is_err());
        let phone = remote.pair(code, "Phone", 1).unwrap();
        assert!(remote.devices().authenticate(&phone.token, 2).is_some());
        assert!(remote.pair(code, "Second phone", 3).is_err(), "used once");
    }

    #[test]
    fn a_pairing_code_expires() {
        let remote = Remote::new(Devices::in_memory());
        listening(&remote);
        let shown = remote.begin_pairing(&on(), 0).unwrap();
        let code = shown.uri.split("code=").nth(1).unwrap();
        let code = code.split('&').next().unwrap();
        assert!(remote.pair(code, "Phone", PAIRING_TTL_MS).is_err());
    }

    #[test]
    fn pairing_needs_the_runner_on_and_tailscale_up() {
        let remote = Remote::new(Devices::in_memory());
        assert!(remote.begin_pairing(&Settings::default(), 0).is_err());
        assert!(remote.begin_pairing(&on(), 0).is_err());
    }

    #[test]
    fn a_revoked_phone_and_a_runner_turned_off_stop_being_welcome() {
        let remote = Remote::new(Devices::in_memory());
        listening(&remote);
        let phone = remote.devices().pair("Phone", 0).unwrap();
        let other = remote.devices().pair("Tablet", 0).unwrap();
        let mut epoch = remote.epoch();
        assert!(remote.welcomes(&phone.device_id));

        remote.revoke(&phone.device_id).unwrap();
        assert!(epoch.has_changed().unwrap());
        epoch.mark_unchanged();
        assert!(!remote.welcomes(&phone.device_id));
        assert!(remote.welcomes(&other.device_id));

        remote.set_listening(false, Listening::default());
        assert!(epoch.has_changed().unwrap());
        assert!(!remote.welcomes(&other.device_id));
    }

    #[test]
    fn a_mac_name_with_spaces_fits_in_the_pairing_uri() {
        let uri = pairing_uri(Ipv4Addr::new(100, 65, 0, 2), 47600, "abc", "Cormac's Mac");
        assert!(uri.ends_with("&name=Cormac%27s%20Mac"), "{uri}");
    }
}

#[cfg(test)]
mod server_tests;
