use std::path::{Path, PathBuf};

use crate::error::{AppError, Result};
use crate::models::ZeroTierConfig;

/// Default ZeroTier One home directory for the current platform.
pub fn zerotier_home_dir() -> PathBuf {
    if cfg!(target_os = "macos") {
        PathBuf::from("/Library/Application Support/ZeroTier/One")
    } else if cfg!(target_os = "windows") {
        PathBuf::from(r"C:\ProgramData\ZeroTier\One")
    } else if cfg!(target_os = "freebsd") {
        PathBuf::from("/var/db/zerotier-one")
    } else {
        PathBuf::from("/var/lib/zerotier-one")
    }
}

/// Candidate authtoken locations in the same order `zerotier-cli` checks them:
/// the per-user copy first, then the system-wide secret.
pub fn default_auth_token_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Some(home) = std::env::var_os("HOME").filter(|h| !h.is_empty()) {
        let home = PathBuf::from(home);
        if cfg!(target_os = "macos") {
            paths.push(home.join("Library/Application Support/ZeroTier/authtoken.secret"));
        } else if !cfg!(target_os = "windows") {
            paths.push(home.join(".zeroTierOneAuthToken"));
        }
    }
    paths.push(zerotier_home_dir().join("authtoken.secret"));
    paths
}

fn read_token_file(path: &Path) -> std::io::Result<String> {
    std::fs::read_to_string(path).map(|s| s.trim().to_string())
}

/// Resolve the ZeroTier API token: an inline `auth_token` wins, then
/// `auth_token_file`, then the platform default locations.
/// Returns the token and whether it was loaded from a file.
pub fn resolve_auth_token(config: &ZeroTierConfig) -> Result<(String, bool)> {
    let inline = config.auth_token.trim();
    if !inline.is_empty() {
        return Ok((inline.to_string(), false));
    }

    if let Some(file) = config
        .auth_token_file
        .as_deref()
        .map(str::trim)
        .filter(|f| !f.is_empty())
    {
        let token = read_token_file(Path::new(file)).map_err(|e| {
            AppError::ConfigError(format!(
                "Failed to read 'zerotier.auth_token_file' ({}): {}",
                file, e
            ))
        })?;
        if token.is_empty() {
            return Err(AppError::ConfigError(format!(
                "ZeroTier auth token file is empty: {}",
                file
            )));
        }
        return Ok((token, true));
    }

    let candidates = default_auth_token_paths();
    for path in &candidates {
        if let Ok(token) = read_token_file(path) {
            if !token.is_empty() {
                tracing::info!("Loaded ZeroTier auth token from {}", path.display());
                return Ok((token, true));
            }
        }
    }

    let tried = candidates
        .iter()
        .map(|p| p.display().to_string())
        .collect::<Vec<_>>()
        .join(", ");
    Err(AppError::ConfigError(format!(
        "Configuration 'zerotier.auth_token' is empty and no readable authtoken.secret was found (tried: {})",
        tried
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zt_config(token: &str, file: Option<String>) -> ZeroTierConfig {
        ZeroTierConfig {
            auth_token: token.to_string(),
            auth_token_file: file,
            address: "http://127.0.0.1:9993".to_string(),
        }
    }

    #[test]
    fn inline_token_takes_precedence() {
        let (token, from_file) =
            resolve_auth_token(&zt_config(" inline ", Some("/nonexistent".into()))).unwrap();
        assert_eq!(token, "inline");
        assert!(!from_file);
    }

    #[test]
    fn reads_token_from_explicit_file() {
        let path =
            std::env::temp_dir().join(format!("ztvrui_test_authtoken_{}", std::process::id()));
        std::fs::write(&path, "secret-token\n").unwrap();
        let (token, from_file) =
            resolve_auth_token(&zt_config("", Some(path.to_string_lossy().to_string()))).unwrap();
        assert_eq!(token, "secret-token");
        assert!(from_file);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn missing_explicit_file_is_an_error() {
        assert!(resolve_auth_token(&zt_config("", Some("/nonexistent/authtoken".into()))).is_err());
    }

    #[test]
    fn platform_home_dir_matches_target() {
        let home = zerotier_home_dir();
        #[cfg(target_os = "macos")]
        assert_eq!(
            home,
            PathBuf::from("/Library/Application Support/ZeroTier/One")
        );
        #[cfg(target_os = "linux")]
        assert_eq!(home, PathBuf::from("/var/lib/zerotier-one"));
        assert!(default_auth_token_paths().ends_with(&[home.join("authtoken.secret")]));
    }
}
