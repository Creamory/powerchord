use std::collections::HashMap;
use std::sync::Arc;

use powerchord_core::{ChordId, HardwareBackend};
use tokio::sync::Mutex;
use tracing::{info, warn};
use zbus::connection::Builder as ConnectionBuilder;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{OwnedValue, Value};
use zbus::interface;

type SharedBackend = Arc<Mutex<Box<dyn HardwareBackend>>>;

fn chord_to_ppd_name(chord: ChordId) -> &'static str {
    match chord {
        ChordId::Low => "power-saver",
        ChordId::Medium => "balanced",
        ChordId::Max | ChordId::MaxLlm => "performance",
    }
}

fn ppd_name_to_chord(name: &str) -> Result<ChordId, zbus::fdo::Error> {
    match name {
        "power-saver" => Ok(ChordId::Low),
        "balanced" => Ok(ChordId::Medium),
        "performance" => Ok(ChordId::Max),
        other => Err(zbus::fdo::Error::InvalidArgs(format!(
            "Unsupported power profile: {other}"
        ))),
    }
}

#[derive(Clone)]
struct HoldEntry {
    cookie: u32,
    profile: String,
    reason: String,
    application_id: String,
}

/// D-Bus bridge implementing `org.freedesktop.UPower.PowerProfiles` and `net.hadess.PowerProfiles`.
struct PowerProfilesBridge {
    backend: SharedBackend,
    holds: Arc<Mutex<Vec<HoldEntry>>>,
    next_cookie: Arc<Mutex<u32>>,
}

impl PowerProfilesBridge {
    fn new(backend: SharedBackend) -> Self {
        Self {
            backend,
            holds: Arc::new(Mutex::new(Vec::new())),
            next_cookie: Arc::new(Mutex::new(1)),
        }
    }

    async fn profiles_payload(&self) -> Vec<HashMap<String, OwnedValue>> {
        let mut list = Vec::with_capacity(3);
        for (name, driver) in [
            ("power-saver", "powerchord"),
            ("balanced", "powerchord"),
            ("performance", "powerchord"),
        ] {
            let mut map = HashMap::new();
            map.insert("Profile".to_string(), Value::from(name).try_to_owned().unwrap());
            map.insert("Driver".to_string(), Value::from(driver).try_to_owned().unwrap());
            list.push(map);
        }
        list
    }
}

#[interface(name = "org.freedesktop.UPower.PowerProfiles")]
impl PowerProfilesBridge {
    #[zbus(property)]
    async fn active_profile(&self) -> String {
        let guard = self.backend.lock().await;
        chord_to_ppd_name(guard.snapshot().active_chord).to_string()
    }

    #[zbus(property)]
    async fn set_active_profile(&self, profile: String) -> zbus::fdo::Result<()> {
        let chord = ppd_name_to_chord(&profile)?;
        let mut guard = self.backend.lock().await;
        guard
            .set_chord(chord)
            .map_err(|e| zbus::fdo::Error::Failed(e.to_string()))?;
        info!(profile = %profile, chord = %chord, "D-Bus ActiveProfile changed");
        Ok(())
    }

    #[zbus(property)]
    async fn profiles(&self) -> Vec<HashMap<String, OwnedValue>> {
        self.profiles_payload().await
    }

    #[zbus(property)]
    async fn actions(&self) -> Vec<String> {
        vec!["trickle_charge".to_string()]
    }

    #[zbus(property)]
    async fn performance_degraded(&self) -> String {
        String::new()
    }

    #[zbus(property)]
    async fn active_profile_holds(&self) -> Vec<HashMap<String, OwnedValue>> {
        let holds = self.holds.lock().await;
        holds
            .iter()
            .map(|h| {
                let mut map = HashMap::new();
                map.insert(
                    "Profile".to_string(),
                    Value::from(h.profile.as_str()).try_to_owned().unwrap(),
                );
                map.insert(
                    "Reason".to_string(),
                    Value::from(h.reason.as_str()).try_to_owned().unwrap(),
                );
                map.insert(
                    "ApplicationId".to_string(),
                    Value::from(h.application_id.as_str())
                        .try_to_owned()
                        .unwrap(),
                );
                map
            })
            .collect()
    }

    async fn hold_profile(
        &self,
        profile: String,
        reason: String,
        application_id: String,
    ) -> zbus::fdo::Result<u32> {
        let chord = ppd_name_to_chord(&profile)?;
        let mut cookie_guard = self.next_cookie.lock().await;
        let cookie = *cookie_guard;
        *cookie_guard = cookie_guard.wrapping_add(1).max(1);
        drop(cookie_guard);

        self.holds.lock().await.push(HoldEntry {
            cookie,
            profile,
            reason,
            application_id,
        });

        let mut backend_guard = self.backend.lock().await;
        let _ = backend_guard.set_chord(chord);
        Ok(cookie)
    }

    async fn release_profile(
        &self,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
        cookie: u32,
    ) -> zbus::fdo::Result<()> {
        let removed = {
            let mut holds = self.holds.lock().await;
            let before = holds.len();
            holds.retain(|h| h.cookie != cookie);
            holds.len() < before
        };
        if removed {
            let _ = Self::profile_released(&emitter, cookie).await;
        }
        Ok(())
    }

    #[zbus(signal)]
    async fn profile_released(emitter: &SignalEmitter<'_>, cookie: u32) -> zbus::Result<()>;
}

/// Legacy `net.hadess.PowerProfiles` interface alias used by older desktop clients.
struct LegacyPowerProfilesBridge {
    inner: PowerProfilesBridge,
}

#[interface(name = "net.hadess.PowerProfiles")]
impl LegacyPowerProfilesBridge {
    #[zbus(property)]
    async fn active_profile(&self) -> String {
        self.inner.active_profile().await
    }

    #[zbus(property)]
    async fn set_active_profile(&self, profile: String) -> zbus::fdo::Result<()> {
        self.inner.set_active_profile(profile).await
    }

    #[zbus(property)]
    async fn profiles(&self) -> Vec<HashMap<String, OwnedValue>> {
        self.inner.profiles_payload().await
    }

    #[zbus(property)]
    async fn actions(&self) -> Vec<String> {
        vec!["trickle_charge".to_string()]
    }

    #[zbus(property)]
    async fn performance_degraded(&self) -> String {
        String::new()
    }

    #[zbus(property)]
    async fn active_profile_holds(&self) -> Vec<HashMap<String, OwnedValue>> {
        self.inner.active_profile_holds().await
    }

    async fn hold_profile(
        &self,
        profile: String,
        reason: String,
        application_id: String,
    ) -> zbus::fdo::Result<u32> {
        self.inner
            .hold_profile(profile, reason, application_id)
            .await
    }

    async fn release_profile(
        &self,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
        cookie: u32,
    ) -> zbus::fdo::Result<()> {
        let removed = {
            let mut holds = self.inner.holds.lock().await;
            let before = holds.len();
            holds.retain(|h| h.cookie != cookie);
            holds.len() < before
        };
        if removed {
            let _ = Self::profile_released(&emitter, cookie).await;
        }
        Ok(())
    }

    #[zbus(signal)]
    async fn profile_released(emitter: &SignalEmitter<'_>, cookie: u32) -> zbus::Result<()>;
}

/// Starts the `UPower.PowerProfiles` D-Bus bridge.
/// Never crashes if `power-profiles-daemon` already owns the name or the bus is unavailable.
pub async fn start_dbus_bridge(
    backend: SharedBackend,
    use_session_bus: bool,
) -> Option<zbus::Connection> {
    let bridge = PowerProfilesBridge::new(Arc::clone(&backend));
    let legacy = LegacyPowerProfilesBridge {
        inner: PowerProfilesBridge {
            backend: Arc::clone(&backend),
            holds: Arc::clone(&bridge.holds),
            next_cookie: Arc::clone(&bridge.next_cookie),
        },
    };

    let builder = if use_session_bus {
        ConnectionBuilder::session()
    } else {
        ConnectionBuilder::system()
    };

    let builder = match builder {
        Ok(b) => b,
        Err(err) => {
            warn!("D-Bus bağlantısı oluşturulamadı; köprü pasif başlatıldı: {err}");
            return None;
        }
    };

    let builder = match builder
        .serve_at("/org/freedesktop/UPower/PowerProfiles", bridge)
        .and_then(|b| b.serve_at("/net/hadess/PowerProfiles", legacy))
    {
        Ok(b) => b,
        Err(err) => {
            warn!("D-Bus nesne yolu kaydedilemedi; köprü pasif başlatıldı: {err}");
            return None;
        }
    };

    let builder = match builder
        .name("org.freedesktop.UPower.PowerProfiles")
        .and_then(|b| b.name("net.hadess.PowerProfiles"))
    {
        Ok(b) => b,
        Err(err) => {
            warn!("D-Bus servis adı alınamadı: {err}");
            return None;
        }
    };

    match builder.build().await {
        Ok(conn) => {
            info!(
                bus = if use_session_bus { "session" } else { "system" },
                "UPower.PowerProfiles D-Bus bridge active"
            );
            Some(conn)
        }
        Err(err) => {
            warn!(
                "power-profiles-daemon aktif olduğu için D-Bus köprüsü pasif başlatıldı ({err})"
            );
            None
        }
    }
}
