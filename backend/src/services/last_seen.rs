use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::Write;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::{Mutex, RwLock};

use crate::error::{AppError, Result};
use crate::services::ZeroTierService;

/// A node counts as online when we received a packet from it within this window.
pub const ONLINE_THRESHOLD_MS: u64 = 3 * 60 * 1000;
pub const LAST_SEEN_FILE_NAME: &str = "last_seen.json";

const POLL_INTERVAL: Duration = Duration::from_secs(30);
const MIN_REFRESH_INTERVAL_MS: u64 = 5_000;
const PERSIST_INTERVAL_MS: u64 = 60_000;
/// Reject timestamps too far in the future (clock skew or garbage data).
const MAX_FUTURE_SKEW_MS: u64 = 24 * 60 * 60 * 1000;
const FILE_VERSION: u32 = 1;

#[derive(Debug, Default, Serialize, Deserialize)]
struct LastSeenFile {
    version: u32,
    nodes: HashMap<String, u64>,
    /// Last known physical IP per node. Optional so older cache files still load.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    physical_ips: HashMap<String, String>,
}

#[derive(Default)]
struct Inner {
    nodes: HashMap<String, u64>,
    physical_ips: HashMap<String, String>,
    self_address: Option<String>,
    dirty: bool,
    last_poll_ms: u64,
    last_persist_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemberLastSeen {
    pub last_seen: Option<u64>,
    pub online: bool,
    pub physical_ip: Option<String>,
}

/// What one `/peer` entry tells us about a node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerObservation {
    pub id: String,
    pub last_receive: u64,
    pub physical_ip: Option<String>,
}

/// Tracks the most recent time each ZeroTier node was heard from, using
/// `paths[].lastReceive` from the local `/peer` API. Values are kept in memory
/// and persisted to a small JSON file so they survive peers dropping out of
/// `/peer` and process restarts.
#[derive(Clone)]
pub struct LastSeenService {
    zerotier: ZeroTierService,
    path: Arc<PathBuf>,
    inner: Arc<RwLock<Inner>>,
    poll_lock: Arc<Mutex<()>>,
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// `last_seen.json` lives next to the config file.
pub fn last_seen_path_for_config(config_path: &str) -> PathBuf {
    match Path::new(config_path).parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir.join(LAST_SEEN_FILE_NAME),
        _ => PathBuf::from(LAST_SEEN_FILE_NAME),
    }
}

pub fn is_node_id(id: &str) -> bool {
    id.len() == 10 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

fn json_u64(value: &Value) -> Option<u64> {
    value
        .as_u64()
        .or_else(|| value.as_f64().filter(|f| *f > 0.0).map(|f| f as u64))
}

/// The IP part of a ZeroTier path address such as `203.0.113.7/9993` or `2001:db8::1/9993`.
pub fn physical_ip_from_path_address(address: &str) -> Option<IpAddr> {
    let ip = address.rsplit_once('/').map_or(address, |(ip, _port)| ip);
    ip.parse().ok()
}

/// Extract the latest `lastReceive` and current physical IP of every peer in a
/// `/peer` response. The physical IP comes from the preferred path, falling back
/// to the path heard from most recently.
pub fn extract_peer_observations(peers: &Value, now: u64) -> Vec<PeerObservation> {
    let Some(peers) = peers.as_array() else {
        return Vec::new();
    };

    peers
        .iter()
        .filter_map(|peer| {
            let id = peer.get("address")?.as_str()?.to_ascii_lowercase();
            if !is_node_id(&id) {
                return None;
            }
            let paths: Vec<(u64, bool, Option<IpAddr>)> = peer
                .get("paths")?
                .as_array()?
                .iter()
                .filter_map(|path| {
                    let ts = path.get("lastReceive").and_then(json_u64)?;
                    if ts == 0 || ts > now.saturating_add(MAX_FUTURE_SKEW_MS) {
                        return None;
                    }
                    let preferred = path.get("preferred").and_then(Value::as_bool) == Some(true);
                    let ip = path
                        .get("address")
                        .and_then(Value::as_str)
                        .and_then(physical_ip_from_path_address);
                    Some((ts, preferred, ip))
                })
                .collect();

            let last_receive = paths.iter().map(|(ts, _, _)| *ts).max()?;
            let physical_ip = paths
                .iter()
                .filter(|(_, _, ip)| ip.is_some())
                .max_by_key(|(ts, preferred, _)| (*preferred, *ts))
                .and_then(|(_, _, ip)| *ip)
                .map(|ip| ip.to_string());
            Some(PeerObservation {
                id,
                last_receive,
                physical_ip,
            })
        })
        .collect()
}

fn merge_observations(inner: &mut Inner, observations: Vec<PeerObservation>) -> bool {
    let mut changed = false;
    for observation in observations {
        let entry = inner.nodes.entry(observation.id.clone()).or_insert(0);
        if observation.last_receive > *entry {
            *entry = observation.last_receive;
            changed = true;
        }
        if let Some(ip) = observation.physical_ip {
            if inner.physical_ips.get(&observation.id) != Some(&ip) {
                inner.physical_ips.insert(observation.id, ip);
                changed = true;
            }
        }
    }
    changed
}

fn load_file(path: &Path) -> Inner {
    let content = match std::fs::read_to_string(path) {
        Ok(content) => content,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Inner::default(),
        Err(e) => {
            tracing::warn!("Failed to read {}: {}", path.display(), e);
            return Inner::default();
        }
    };

    match serde_json::from_str::<LastSeenFile>(&content) {
        Ok(file) => Inner {
            nodes: file
                .nodes
                .into_iter()
                .filter(|(id, ts)| is_node_id(id) && *ts > 0)
                .map(|(id, ts)| (id.to_ascii_lowercase(), ts))
                .collect(),
            physical_ips: file
                .physical_ips
                .into_iter()
                .filter(|(id, ip)| is_node_id(id) && ip.parse::<IpAddr>().is_ok())
                .map(|(id, ip)| (id.to_ascii_lowercase(), ip))
                .collect(),
            ..Inner::default()
        },
        Err(e) => {
            tracing::warn!("Ignoring malformed {}: {}", path.display(), e);
            Inner::default()
        }
    }
}

fn write_file_atomically(path: &Path, content: &str) -> Result<()> {
    let tmp_path = path.with_extension("json.tmp");

    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }

    {
        let mut file = options.open(&tmp_path)?;
        file.write_all(content.as_bytes())?;
        let _ = file.sync_all();
    }

    if let Err(e) = std::fs::rename(&tmp_path, path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(AppError::IoError(e));
    }
    Ok(())
}

impl LastSeenService {
    pub fn new(zerotier: ZeroTierService, path: PathBuf) -> Self {
        let inner = load_file(&path);
        tracing::info!(
            "Last seen cache: {} ({} nodes)",
            path.display(),
            inner.nodes.len()
        );

        Self {
            zerotier,
            path: Arc::new(path),
            inner: Arc::new(RwLock::new(inner)),
            poll_lock: Arc::new(Mutex::new(())),
        }
    }

    /// Poll `/peer` in the background and flush the cache periodically.
    pub fn spawn_poller(&self) {
        let service = self.clone();
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(POLL_INTERVAL);
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                ticker.tick().await;
                service.refresh().await;
                service.persist(false).await;
            }
        });
    }

    /// Pull fresh data from `/peer`, rate-limited so frequent UI polling does not
    /// hammer the ZeroTier service. Failures are logged and leave the cache intact.
    pub async fn refresh(&self) {
        let Ok(_guard) = self.poll_lock.try_lock() else {
            return;
        };

        let now = now_ms();
        let needs_self_address = {
            let inner = self.inner.read().await;
            if now.saturating_sub(inner.last_poll_ms) < MIN_REFRESH_INTERVAL_MS {
                return;
            }
            inner.self_address.is_none()
        };

        let self_address = if needs_self_address {
            match self.zerotier.get_json("/status").await {
                Ok(status) => status
                    .get("address")
                    .and_then(Value::as_str)
                    .map(str::to_ascii_lowercase)
                    .filter(|a| is_node_id(a)),
                Err(e) => {
                    tracing::debug!("Last seen: failed to query /status: {}", e);
                    None
                }
            }
        } else {
            None
        };

        let observations = match self.zerotier.get_json("/peer").await {
            Ok(peers) => Some(extract_peer_observations(&peers, now)),
            Err(e) => {
                tracing::debug!("Last seen: failed to query /peer: {}", e);
                None
            }
        };

        let mut inner = self.inner.write().await;
        inner.last_poll_ms = now;
        if self_address.is_some() {
            inner.self_address = self_address;
        }
        if let Some(observations) = observations {
            if merge_observations(&mut inner, observations) {
                inner.dirty = true;
            }
        }
    }

    /// Write the cache to disk if it changed. Without `force`, writes are throttled.
    pub async fn persist(&self, force: bool) {
        let content = {
            let mut inner = self.inner.write().await;
            let now = now_ms();
            if !inner.dirty
                || (!force && now.saturating_sub(inner.last_persist_ms) < PERSIST_INTERVAL_MS)
            {
                return;
            }
            let file = LastSeenFile {
                version: FILE_VERSION,
                nodes: inner.nodes.clone(),
                physical_ips: inner.physical_ips.clone(),
            };
            match serde_json::to_string_pretty(&file) {
                Ok(content) => {
                    inner.dirty = false;
                    inner.last_persist_ms = now;
                    content
                }
                Err(e) => {
                    tracing::warn!("Failed to serialize last seen cache: {}", e);
                    return;
                }
            }
        };

        let path = Arc::clone(&self.path);
        let result =
            tokio::task::spawn_blocking(move || write_file_atomically(&path, &content)).await;
        if !matches!(result, Ok(Ok(()))) {
            tracing::warn!("Failed to write {}", self.path.display());
            self.inner.write().await.dirty = true;
        }
    }

    /// Last seen info for the given member IDs. The controller host itself never
    /// appears in `/peer`, so it is always reported as online with no physical IP.
    pub async fn lookup(&self, member_ids: &[String], now: u64) -> HashMap<String, MemberLastSeen> {
        let inner = self.inner.read().await;
        member_ids
            .iter()
            .map(|id| {
                let id = id.to_ascii_lowercase();
                let info = if inner.self_address.as_deref() == Some(id.as_str()) {
                    MemberLastSeen {
                        last_seen: Some(now),
                        online: true,
                        physical_ip: None,
                    }
                } else {
                    let last_seen = inner.nodes.get(&id).copied();
                    MemberLastSeen {
                        last_seen,
                        online: last_seen
                            .is_some_and(|ts| now.saturating_sub(ts) <= ONLINE_THRESHOLD_MS),
                        physical_ip: inner.physical_ips.get(&id).cloned(),
                    }
                };
                (id, info)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::ZeroTierConfig;
    use serde_json::json;

    fn test_service(path: PathBuf) -> LastSeenService {
        LastSeenService::new(
            ZeroTierService::new(ZeroTierConfig {
                auth_token: "token".to_string(),
                auth_token_file: None,
                address: "http://127.0.0.1:1".to_string(),
            }),
            path,
        )
    }

    fn temp_path(suffix: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "ztvrui_test_last_seen_{}_{}_{}.json",
            suffix,
            std::process::id(),
            now_ms()
        ))
    }

    fn observation(id: &str, last_receive: u64, physical_ip: Option<&str>) -> PeerObservation {
        PeerObservation {
            id: id.to_string(),
            last_receive,
            physical_ip: physical_ip.map(str::to_string),
        }
    }

    #[test]
    fn parses_physical_ip_from_path_address() {
        assert_eq!(
            physical_ip_from_path_address("203.0.113.7/9993"),
            Some("203.0.113.7".parse().unwrap())
        );
        assert_eq!(
            physical_ip_from_path_address("2001:db8::1/9993"),
            Some("2001:db8::1".parse().unwrap())
        );
        assert_eq!(
            physical_ip_from_path_address("2001:db8::1"),
            Some("2001:db8::1".parse().unwrap())
        );
        assert_eq!(physical_ip_from_path_address("garbage/9993"), None);
    }

    #[test]
    fn extracts_latest_last_receive_and_physical_ip_per_peer() {
        let now = 1_765_000_000_000;
        let peers = json!([
            {
                "address": "ABCDEF0123",
                "paths": [
                    { "lastReceive": now - 5_000, "preferred": true, "address": "203.0.113.7/9993" },
                    { "lastReceive": now - 1_000, "preferred": false, "address": "198.51.100.2/41234" }
                ]
            },
            {
                "address": "5555555555",
                "paths": [
                    { "lastReceive": now - 9_000, "address": "192.0.2.1/9993" },
                    { "lastReceive": now - 2_000, "address": "2001:db8::5/9993" }
                ]
            },
            { "address": "6666666666", "paths": [{ "lastReceive": now - 1 }] },
            { "address": "1111111111", "paths": [] },
            { "address": "2222222222" },
            { "address": "not-a-node", "paths": [{ "lastReceive": now }] },
            { "address": "3333333333", "paths": [{ "lastReceive": now + MAX_FUTURE_SKEW_MS + 1 }] },
            { "address": "4444444444", "paths": [{ "lastReceive": 0 }] }
        ]);

        assert_eq!(
            extract_peer_observations(&peers, now),
            vec![
                observation("abcdef0123", now - 1_000, Some("203.0.113.7")),
                observation("5555555555", now - 2_000, Some("2001:db8::5")),
                observation("6666666666", now - 1, None),
            ]
        );
        assert!(extract_peer_observations(&json!({"error": "x"}), now).is_empty());
    }

    #[test]
    fn merge_keeps_newest_timestamp_and_last_known_ip() {
        let mut inner = Inner::default();
        inner.nodes.insert("abcdef0123".to_string(), 200);
        inner
            .physical_ips
            .insert("abcdef0123".to_string(), "192.0.2.1".to_string());

        assert!(!merge_observations(
            &mut inner,
            vec![observation("abcdef0123", 100, None)]
        ));
        assert!(merge_observations(
            &mut inner,
            vec![
                observation("abcdef0123", 300, Some("192.0.2.9")),
                observation("1234567890", 50, None)
            ]
        ));
        assert_eq!(inner.nodes["abcdef0123"], 300);
        assert_eq!(inner.nodes["1234567890"], 50);
        assert_eq!(inner.physical_ips["abcdef0123"], "192.0.2.9");
        assert!(!inner.physical_ips.contains_key("1234567890"));
    }

    #[test]
    fn cache_file_lives_next_to_config() {
        assert_eq!(
            last_seen_path_for_config("/etc/ztvrui/config.json"),
            PathBuf::from("/etc/ztvrui/last_seen.json")
        );
        assert_eq!(
            last_seen_path_for_config("config.json"),
            PathBuf::from("last_seen.json")
        );
    }

    #[tokio::test]
    async fn persists_and_reloads_cache_and_reports_status() {
        let path = temp_path("roundtrip");
        let now = now_ms();
        let service = test_service(path.clone());
        {
            let mut inner = service.inner.write().await;
            merge_observations(
                &mut inner,
                vec![
                    observation("abcdef0123", now - 1_000, Some("203.0.113.7")),
                    observation("1234567890", now - ONLINE_THRESHOLD_MS - 1, None),
                ],
            );
            inner.dirty = true;
        }
        service.persist(true).await;

        let reloaded = test_service(path.clone());
        let ids = vec![
            "ABCDEF0123".to_string(),
            "1234567890".to_string(),
            "ffffffffff".to_string(),
        ];
        let result = reloaded.lookup(&ids, now).await;
        assert_eq!(
            result["abcdef0123"],
            MemberLastSeen {
                last_seen: Some(now - 1_000),
                online: true,
                physical_ip: Some("203.0.113.7".to_string()),
            }
        );
        assert_eq!(
            result["1234567890"],
            MemberLastSeen {
                last_seen: Some(now - ONLINE_THRESHOLD_MS - 1),
                online: false,
                physical_ip: None,
            }
        );
        assert_eq!(
            result["ffffffffff"],
            MemberLastSeen {
                last_seen: None,
                online: false,
                physical_ip: None,
            }
        );

        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn loads_cache_file_without_physical_ips() {
        let path = temp_path("v1");
        std::fs::write(&path, r#"{"version":1,"nodes":{"abcdef0123":1000}}"#).unwrap();
        let inner = load_file(&path);
        assert_eq!(inner.nodes["abcdef0123"], 1000);
        assert!(inner.physical_ips.is_empty());
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn malformed_cache_file_is_ignored() {
        let path = temp_path("malformed");
        std::fs::write(&path, "{not json").unwrap();
        assert!(load_file(&path).nodes.is_empty());
        let _ = std::fs::remove_file(path);
    }
}
