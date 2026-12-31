use crate::config::MongoConfig;

pub fn build_uri(cfg: &MongoConfig) -> String {
    let mut result = format!("{}://", cfg.protocol);

    if let (Some(username), Some(password)) = (&cfg.username, &cfg.password) {
        if !username.is_empty() && !password.is_empty() {
            let encoded_user = url_encode(username);
            let encoded_pass = url_encode(password);
            result.push_str(&format!("{}:{}@", encoded_user, encoded_pass));
        }
    }

    if let Some(hosts) = &cfg.hosts {
        if !hosts.is_empty() {
            result.push_str(&hosts.join(","));
        }
    }

    let db = &cfg.database;
    if !db.is_empty() {
        result.push_str(&format!("/{}", db));
    }

    let mut params = Vec::new();

    if cfg.ssl {
        params.push("ssl=true".to_string());
    }

    if let Some(replica_set) = &cfg.replica_set {
        if !replica_set.is_empty() {
            params.push(format!("replicaSet={}", url_encode(replica_set)));
        }
    }

    if !cfg.auth_source.is_empty() {
        params.push(format!("authSource={}", url_encode(&cfg.auth_source)));
    }

    if let Some(app_name) = &cfg.app_name {
        if !app_name.is_empty() {
            params.push(format!("appName={}", url_encode(app_name)));
        }
    }

    // Timeouts are structured config fields, so append them directly instead
    // of scanning the whole URI for substrings that credentials or appName
    // could contain.
    params.push(format!("connectTimeoutMS={}", cfg.connect_timeout_ms));
    params.push(format!(
        "serverSelectionTimeoutMS={}",
        cfg.server_selection_timeout_ms
    ));

    result.push_str(&format!("?{}", params.join("&")));

    result
}

pub fn redact_credentials(uri: &str) -> String {
    // Only userinfo before the final '@' in the authority is a credential.
    // Scanning the whole URI would corrupt query values containing '@' (e.g.
    // appName=x@y) and could leave an unescaped password tail unredacted.
    let Some(scheme_end) = uri.find("://").map(|i| i + 3) else {
        return uri.to_string();
    };
    let authority_end = uri[scheme_end..]
        .find(['/', '?'])
        .map(|i| scheme_end + i)
        .unwrap_or(uri.len());
    let authority = &uri[scheme_end..authority_end];
    let Some(at) = authority.rfind('@') else {
        return uri.to_string();
    };
    format!(
        "{}<credentials>@{}",
        &uri[..scheme_end],
        &uri[scheme_end + at + 1..]
    )
}

fn url_encode(s: &str) -> String {
    // Percent-encode everything the MongoDB URI grammar treats specially,
    // plus any non-ASCII byte: credentials with %, +, ; or CJK characters
    // would otherwise拼出 a malformed URI that fails auth or dials the
    // wrong host.
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        match b {
            b':' => out.push_str("%3A"),
                b'/' => out.push_str("%2F"),
                b'@' => out.push_str("%40"),
                b'#' => out.push_str("%23"),
                b'?' => out.push_str("%3F"),
                b'&' => out.push_str("%26"),
                b'=' => out.push_str("%3D"),
                b' ' => out.push_str("%20"),
                b'+' => out.push_str("%2B"),
                b';' => out.push_str("%3B"),
                b'%' => out.push_str("%25"),
                _ if (b as char).is_ascii_graphic() => out.push(b as char),
                _ => {
                    out.push_str(&format!("%{b:02X}"));
                }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redaction_only_removes_authority_userinfo() {
        let plain = "mongodb://localhost:27017/?appName=dev@local";
        assert_eq!(redact_credentials(plain), plain);
        let secret = "mongodb://user:p@ss@example.com:27017/db?appName=x@y";
        let redacted = redact_credentials(secret);
        assert!(redacted.starts_with("mongodb://<credentials>@example.com"), "{redacted}");
        assert!(redacted.contains("appName=x@y"), "{redacted}");
        assert!(!redacted.contains("p@ss"), "{redacted}");
    }

    #[test]
    fn default_mongo_timeouts_are_short_and_built_into_uri() {
        let cfg = MongoConfig::default();
        assert_eq!(cfg.connect_timeout_ms, 3000);
        assert_eq!(cfg.server_selection_timeout_ms, 5000);
        let uri = build_uri(&cfg);
        assert!(uri.contains("connectTimeoutMS=3000"), "{uri}");
        assert!(uri.contains("serverSelectionTimeoutMS=5000"), "{uri}");
    }

    #[test]
    fn build_uri_encodes_query_values_and_appends_timeouts_once() {
        use std::collections::HashMap;
        let cfg = MongoConfig {
            protocol: "mongodb".into(),
            database: "flowdesk".into(),
            username: Some("user".into()),
            password: Some("p@ss connectTimeoutMS=1".into()),
            auth_source: "a/b".into(),
            ssl: true,
            replica_set: Some("rs 1&x".into()),
            app_name: Some("FlowDesk 桌面 & connectTimeoutMS=1".into()),
            hosts: Some(vec!["localhost:27017".into()]),
            connect_timeout_ms: 3000,
            server_selection_timeout_ms: 5000,
            collection: "daily_stats".into(),
            fallback: None,
            sync: None,
        };
        let uri = build_uri(&cfg);
        assert!(uri.contains("replicaSet=rs%201%26x"), "{uri}");
        assert!(uri.contains("authSource=a%2Fb"), "{uri}");
        assert!(
            uri.contains("appName=FlowDesk%20%E6%A1%8C%E9%9D%A2%20%26%20connectTimeoutMS%3D1"),
            "{uri}"
        );
        let (_, query) = uri.split_once('?').expect("query string");
        let params: HashMap<&str, &str> = query
            .split('&')
            .filter_map(|pair| pair.split_once('='))
            .collect();
        assert_eq!(params.get("connectTimeoutMS"), Some(&"3000"), "{uri}");
        assert_eq!(
            params.get("serverSelectionTimeoutMS"),
            Some(&"5000"),
            "{uri}"
        );
        assert_eq!(query.matches("connectTimeoutMS=").count(), 1, "{uri}");
        assert_eq!(
            query.matches("serverSelectionTimeoutMS=").count(),
            1,
            "{uri}"
        );
    }
}
