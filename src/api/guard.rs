use super::*;

#[cfg(test)]
mod tests;

pub(super) fn normalize_host(host: &str) -> String {
    let lower = host.trim().to_ascii_lowercase();
    let unbracketed = lower
        .strip_prefix('[')
        .and_then(|inner| inner.strip_suffix(']'))
        .unwrap_or(lower.as_str());
    unbracketed.trim_end_matches('.').to_string()
}

pub(super) fn is_wildcard_host(host: &str) -> bool {
    matches!(normalize_host(host).as_str(), "0.0.0.0" | "::" | "*")
}

/// Whether a configured bind host only accepts loopback connections.
pub fn is_loopback_host(host: &str) -> bool {
    let normalized = normalize_host(host);
    if normalized.is_empty() {
        return false;
    }
    if normalized == "localhost" {
        return true;
    }
    matches!(normalized.parse::<IpAddr>(), Ok(ip) if ip.is_loopback())
}

pub(super) fn parse_port(port: &str) -> Option<u16> {
    if port.is_empty() || !port.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let parsed: u16 = port.parse().ok()?;
    (parsed != 0).then_some(parsed)
}

/// Parse an HTTP `Host`/authority value into a normalized hostname and an
/// optional explicit port. Rejects paths, userinfo, whitespace and unbracketed
/// IPv6 literals.
pub(super) fn split_authority(authority: &str) -> Option<(String, Option<u16>)> {
    if authority.is_empty()
        || authority.len() > 255
        || authority.chars().any(|ch| {
            ch.is_control()
                || ch.is_whitespace()
                || matches!(ch, '/' | '\\' | '@' | '?' | '#' | ',' | ';')
        })
    {
        return None;
    }
    if let Some(rest) = authority.strip_prefix('[') {
        let (inside, after) = rest.split_once(']')?;
        inside.parse::<std::net::Ipv6Addr>().ok()?;
        let host = format!("[{}]", inside);
        if after.is_empty() {
            return Some((normalize_host(&host), None));
        }
        let port = parse_port(after.strip_prefix(':')?)?;
        return Some((normalize_host(&host), Some(port)));
    }
    if authority.matches(':').count() > 1 {
        return None;
    }
    let (host_part, port) = match authority.split_once(':') {
        Some((host, port)) => (host, Some(parse_port(port)?)),
        None => (authority, None),
    };
    if host_part.is_empty() {
        return None;
    }
    let normalized = normalize_host(host_part);
    if normalized.is_empty()
        || !normalized
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '.' | '_'))
    {
        return None;
    }
    Some((normalized, port))
}

pub(super) fn is_allowed_hostname(config: &Config, hostname: &str) -> bool {
    let configured = normalize_host(&config.host);
    hostname == configured
        || is_loopback_host(hostname)
        || (is_wildcard_host(&configured) && hostname.parse::<IpAddr>().is_ok())
}

pub(super) fn host_allowed(config: &Config, authority: &str) -> bool {
    let Some((hostname, port)) = split_authority(authority) else {
        return false;
    };
    // Plain HTTP default port is 80 when the Host header omits it.
    if port.unwrap_or(80) != config.port {
        return false;
    }
    is_allowed_hostname(config, &hostname)
}

pub(super) fn origin_allowed(config: &Config, host_header: &str, origin: &str) -> bool {
    let Some((scheme, authority)) = origin.split_once("://") else {
        return false;
    };
    // This compatibility server is plain HTTP; an HTTPS page is a different
    // origin even if host and port collide.
    if !scheme.eq_ignore_ascii_case("http") {
        return false;
    }
    let Some((origin_host, origin_port)) = split_authority(authority) else {
        return false;
    };
    let origin_effective_port = origin_port.unwrap_or(80);
    if origin_effective_port != config.port || !is_allowed_hostname(config, &origin_host) {
        return false;
    }
    let Some((host_hostname, host_port)) = split_authority(host_header) else {
        return false;
    };
    host_hostname == origin_host && host_port.unwrap_or(80) == origin_effective_port
}

pub(super) fn sec_fetch_site_allowed(value: &str) -> bool {
    !matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "cross-site" | "same-site"
    )
}

pub(super) fn configured_api_token(config: &Config) -> Option<&str> {
    config
        .api_token
        .as_deref()
        .filter(|token| !token.trim().is_empty())
}

pub(super) fn tokens_match(expected: &str, provided: &str) -> bool {
    let expected = expected.as_bytes();
    let provided = provided.as_bytes();
    if expected.len() != provided.len() {
        return false;
    }
    let mut diff = 0u8;
    for (left, right) in expected.iter().zip(provided.iter()) {
        diff |= left ^ right;
    }
    diff == 0
}

pub(super) fn request_has_token(headers: &HeaderMap, expected: &str) -> bool {
    let header_token_ok = headers.get_all("x-api-token").iter().any(|value| {
        value
            .to_str()
            .ok()
            .is_some_and(|token| tokens_match(expected, token.trim()))
    });
    if header_token_ok {
        return true;
    }
    headers
        .get_all(axum::http::header::AUTHORIZATION)
        .iter()
        .any(|value| {
            value.to_str().ok().is_some_and(|raw| {
                raw.trim()
                    .split_once(' ')
                    .is_some_and(|(scheme, token)| {
                        scheme.eq_ignore_ascii_case("bearer")
                            && tokens_match(expected, token.trim())
                    })
            })
        })
}

pub(super) fn is_sensitive_path(path: &str) -> bool {
    let normalized = path.trim_end_matches('/');
    matches!(
        normalized,
        "/keycounts"
            | "/history"
            | "/events"
            | "/api/daily-totals"
            | "/api/daily-summary"
            | "/api/daily-app-stats"
            | "/api/network"
            | "/api/export"
            | "/api/export/progress"
            | "/api/export/progress/stream"
            | "/api/import"
    )
}

pub(super) fn request_guard_error(status: StatusCode, message: &str) -> (StatusCode, Json<Value>) {
    (status, Json(json!({ "error": message })))
}

pub(super) fn validate_request_headers(
    config: &Config,
    headers: &HeaderMap,
    path: &str,
) -> Result<(), (StatusCode, Json<Value>)> {
    let normalized_path = path.trim_end_matches('/');
    if normalized_path == "/api/import" {
        if let Some(length) = headers
            .get(axum::http::header::CONTENT_LENGTH)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.trim().parse::<u64>().ok())
        {
            if length > crate::runtime::MAX_IMPORT_BYTES as u64 {
                return Err(request_guard_error(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    "Import body exceeds the 100MB limit.",
                ));
            }
        }
    }

    let host_values: Vec<&str> = headers
        .get_all(axum::http::header::HOST)
        .iter()
        .map(|value| value.to_str().ok().map(str::trim))
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| request_guard_error(StatusCode::FORBIDDEN, "Invalid Host header."))?;
    if host_values.len() != 1 || host_values[0].is_empty() {
        return Err(request_guard_error(
            StatusCode::FORBIDDEN,
            "Missing or duplicate Host header.",
        ));
    }
    let host_header = host_values[0];
    if !host_allowed(config, host_header) {
        return Err(request_guard_error(
            StatusCode::FORBIDDEN,
            "Host header is not allowed.",
        ));
    }

    for origin in headers.get_all(axum::http::header::ORIGIN) {
        let origin = origin
            .to_str()
            .map_err(|_| request_guard_error(StatusCode::FORBIDDEN, "Invalid Origin header."))?;
        if !origin_allowed(config, host_header, origin) {
            return Err(request_guard_error(
                StatusCode::FORBIDDEN,
                "Origin is not allowed.",
            ));
        }
    }

    for site in headers.get_all("sec-fetch-site") {
        let site = site.to_str().map_err(|_| {
            request_guard_error(StatusCode::FORBIDDEN, "Invalid Sec-Fetch-Site header.")
        })?;
        if !sec_fetch_site_allowed(site) {
            return Err(request_guard_error(
                StatusCode::FORBIDDEN,
                "Cross-site requests are not allowed.",
            ));
        }
    }

    if is_sensitive_path(path) {
        if let Some(expected) = configured_api_token(config) {
            if !request_has_token(headers, expected) {
                return Err(request_guard_error(
                    StatusCode::UNAUTHORIZED,
                    "Missing or invalid API token.",
                ));
            }
        }
    }
    Ok(())
}

pub(super) async fn request_guard(State(state): State<AppState>, request: Request, next: Next) -> Response {
    let path = request.uri().path().to_string();
    if let Err((status, body)) =
        validate_request_headers(&state.runtime.config, request.headers(), &path)
    {
        return (status, body).into_response();
    }
    next.run(request).await
}
