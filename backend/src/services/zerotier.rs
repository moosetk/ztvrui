use crate::error::{AppError, Result};
use crate::models::ZeroTierConfig;
use axum::body::Bytes;
use axum::http::HeaderValue;
use reqwest::header::CONTENT_TYPE;
use reqwest::{Client, Method, StatusCode};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Semaphore;

/// ZeroTier's local API resets new connections once roughly 8 are opened at once.
const MAX_CONCURRENT_REQUESTS: usize = 4;
const CONNECT_RETRY_DELAYS: [Duration; 3] = [
    Duration::from_millis(50),
    Duration::from_millis(150),
    Duration::from_millis(400),
];

#[derive(Clone)]
pub struct ZeroTierService {
    client: Client,
    config: Arc<ZeroTierConfig>,
    limiter: Arc<Semaphore>,
}

pub struct ZeroTierResponse {
    pub status: StatusCode,
    pub content_type: Option<HeaderValue>,
    pub body: Bytes,
}

fn forward_error(method: &Method, endpoint: &str, error: &reqwest::Error) -> AppError {
    tracing::warn!("ZeroTier {} {} failed: {:#}", method, endpoint, error);
    AppError::ZeroTierError(format!("Failed to forward request: {}", error))
}

pub fn validate_zerotier_endpoint(endpoint: &str) -> Result<()> {
    if !endpoint.starts_with('/') || endpoint.starts_with("//") {
        return Err(AppError::BadRequest(
            "Invalid ZeroTier API path".to_string(),
        ));
    }

    if endpoint.contains("..")
        || endpoint.contains('\\')
        || endpoint.contains('@')
        || endpoint.contains('#')
        || endpoint
            .bytes()
            .any(|b| b.is_ascii_control() || b.is_ascii_whitespace())
    {
        return Err(AppError::BadRequest(
            "Invalid ZeroTier API path".to_string(),
        ));
    }

    let lower = endpoint.to_ascii_lowercase();
    if lower.contains("%2e") || lower.contains("%2f") || lower.contains("%5c") {
        return Err(AppError::BadRequest(
            "Invalid ZeroTier API path".to_string(),
        ));
    }

    Ok(())
}

impl ZeroTierService {
    pub fn new(config: ZeroTierConfig) -> Self {
        let client = Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(15))
            .build()
            .unwrap_or_else(|_| Client::new());

        Self {
            client,
            config: Arc::new(config),
            limiter: Arc::new(Semaphore::new(MAX_CONCURRENT_REQUESTS)),
        }
    }

    pub async fn forward_request(
        &self,
        endpoint: &str,
        query: Option<&str>,
        method: Method,
        content_type: Option<&HeaderValue>,
        body: Bytes,
    ) -> Result<ZeroTierResponse> {
        validate_zerotier_endpoint(endpoint)?;

        let base = self.config.address.trim_end_matches('/');
        let url = match query {
            Some(q) if !q.is_empty() => {
                if q.contains('#') || q.bytes().any(|b| b.is_ascii_control()) {
                    return Err(AppError::BadRequest(
                        "Invalid ZeroTier query string".to_string(),
                    ));
                }
                format!("{}{}?{}", base, endpoint, q)
            }
            _ => format!("{}{}", base, endpoint),
        };

        let content_type = (!body.is_empty()).then(|| {
            content_type
                .and_then(|v| v.to_str().ok())
                .unwrap_or("application/json")
                .to_string()
        });

        // Held until the body is read, so it bounds open connections, not just sends.
        let _permit = self
            .limiter
            .acquire()
            .await
            .map_err(|e| AppError::ZeroTierError(e.to_string()))?;

        let mut retry_delays = CONNECT_RETRY_DELAYS.iter();
        let response = loop {
            let mut request = self
                .client
                .request(method.clone(), &url)
                .header("X-ZT1-AUTH", &self.config.auth_token)
                .body(body.clone());
            if let Some(ct) = &content_type {
                request = request.header("Content-Type", ct);
            }

            match request.send().await {
                Ok(response) => break response,
                // A failed connect means the request never reached ZeroTier, so it is safe to resend.
                Err(e) if e.is_connect() => match retry_delays.next() {
                    Some(delay) => tokio::time::sleep(*delay).await,
                    None => return Err(forward_error(&method, endpoint, &e)),
                },
                Err(e) => return Err(forward_error(&method, endpoint, &e)),
            }
        };

        let status = response.status();
        let content_type = response.headers().get(CONTENT_TYPE).cloned();
        let body = response
            .bytes()
            .await
            .map_err(|e| forward_error(&method, endpoint, &e))?;
        Ok(ZeroTierResponse {
            status,
            content_type,
            body,
        })
    }

    pub async fn get_json(&self, endpoint: &str) -> Result<serde_json::Value> {
        let response = self
            .forward_request(endpoint, None, Method::GET, None, Bytes::new())
            .await?;
        if !response.status.is_success() {
            return Err(AppError::ZeroTierError(format!(
                "GET {} returned {}",
                endpoint, response.status
            )));
        }
        serde_json::from_slice(&response.body)
            .map_err(|e| AppError::ZeroTierError(format!("Invalid JSON from {}: {}", endpoint, e)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_zerotier_endpoints() {
        assert!(validate_zerotier_endpoint("/status").is_ok());
        assert!(validate_zerotier_endpoint("/controller/network/0123456789abcdef").is_ok());

        for bad in [
            "status",
            "//evil.com/status",
            "/../etc/passwd",
            "/controller/%2e%2e/status",
            "/controller/%2f/status",
            "/controller\\status",
            "/status#frag",
            "/status with space",
        ] {
            assert!(
                validate_zerotier_endpoint(bad).is_err(),
                "Expected {bad} to be rejected"
            );
        }
    }
}
