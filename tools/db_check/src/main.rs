use std::io::Write;
use std::net::{TcpStream, ToSocketAddrs};
use std::path::Path;
use std::time::{Duration, Instant};

use rusqlite::OpenFlags;
use serde::Deserialize;

use flowdesk_common::config::DatabaseConfig;

#[derive(Deserialize)]
struct Config {
    database: DatabaseConfig,
}

fn check_sqlite(cfg: &flowdesk_common::config::SqliteConfig) -> bool {
    print!("\n  file:  {}", cfg.path);

    let path = Path::new(&cfg.path);
    if !path.exists() {
        println!("  \x1b[31m✗ not found\x1b[0m");
        return false;
    }

    let open_start = Instant::now();
    match rusqlite::Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY) {
        Ok(conn) => {
            let dur = open_start.elapsed();
            println!("  \x1b[32m✓ opened\x1b[0m  ({:.1}ms)", dur.as_secs_f64() * 1000.0);
            let query_start = Instant::now();
            let table_exists: Result<i64, rusqlite::Error> = conn.query_row(
                "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1",
                [cfg.table.as_str()],
                |row| row.get(0),
            );
            let dur = query_start.elapsed();
            match table_exists {
                Ok(_) => {
                    println!(
                        "  query: \x1b[32m✓ table {}\x1b[0m  ({:.1}ms)",
                        cfg.table,
                        dur.as_secs_f64() * 1000.0
                    );
                    true
                }
                Err(e) => {
                    println!(
                        "  query: \x1b[31m✗ table {} missing\x1b[0m  {e}",
                        cfg.table
                    );
                    false
                }
            }
        }
        Err(e) => {
            let dur = open_start.elapsed();
            println!("\x1b[31m✗ failed\x1b[0m  ({:.1}ms)  {e}", dur.as_secs_f64() * 1000.0);
            false
        }
    }
}

fn redacted_uri(uri: &str) -> String {
    flowdesk_common::database::redact_credentials(uri)
}

fn extract_hosts(uri: &str) -> (bool, Vec<String>) {
    let (scheme, after_scheme) = match uri.find("://") {
        Some(pos) => (&uri[..pos], &uri[pos + 3..]),
        None => ("", uri),
    };
    let is_srv = scheme.eq_ignore_ascii_case("mongodb+srv");
    let authority = after_scheme.split(['/', '?']).next().unwrap_or(after_scheme);
    let host_part = authority.rsplit('@').next().unwrap_or(authority);
    let hosts = if host_part.is_empty() {
        Vec::new()
    } else {
        host_part
            .split(',')
            .map(str::trim)
            .filter(|h| !h.is_empty())
            .map(str::to_string)
            .collect()
    };
    (is_srv, hosts)
}

fn split_host_port(host: &str) -> (&str, u16) {
    if let Some(rest) = host.strip_prefix('[') {
        if let Some((v6, tail)) = rest.split_once(']') {
            if let Some(port) = tail.strip_prefix(':').and_then(|p| p.parse::<u16>().ok()) {
                return (v6, port);
            }
            return (v6, 27017);
        }
    }
    if let Some((name, port)) = host.rsplit_once(':') {
        if !name.is_empty() && !name.contains(':') {
            if let Ok(port) = port.parse::<u16>() {
                return (name, port);
            }
        }
    }
    (host, 27017)
}

fn check_mongodb(cfg: &flowdesk_common::config::MongoConfig) -> bool {
    let uri = flowdesk_common::database::build_uri(cfg);

    println!("\n  uri:   {}", redacted_uri(&uri));

    let (is_srv, hosts) = extract_hosts(&uri);
    if is_srv {
        println!("  dns/tcp: skipped for mongodb+srv (driver resolves SRV/TXT records)");
    } else if !hosts.is_empty() {
        for host in &hosts {
            let (name, port) = split_host_port(host);
            print!("  dns/tcp: resolving {} ... ", host);
            let _ = std::io::stdout().flush();
            let dns_start = Instant::now();
            match (name, port).to_socket_addrs() {
                Ok(addrs) => {
                    let addrs: Vec<_> = addrs.collect();
                    if addrs.is_empty() {
                        println!(
                            "\x1b[31m✗ no addresses\x1b[0m  ({:.1}ms)",
                            dns_start.elapsed().as_secs_f64() * 1000.0
                        );
                        continue;
                    }
                    println!(
                        "\x1b[32m{} ✓\x1b[0m  ({:.1}ms)",
                        addrs[0].ip(),
                        dns_start.elapsed().as_secs_f64() * 1000.0
                    );
                    for addr in addrs {
                        print!("  tcp:    connecting {} ... ", addr);
                        let _ = std::io::stdout().flush();
                        let tcp_start = Instant::now();
                        match TcpStream::connect_timeout(&addr, Duration::from_secs(5)) {
                            Ok(_) => {
                                println!(
                                    "\x1b[32m✓\x1b[0m  ({:.1}ms)",
                                    tcp_start.elapsed().as_secs_f64() * 1000.0
                                );
                                break;
                            }
                            Err(e) => {
                                println!(
                                    "\x1b[31m✗\x1b[0m  ({:.1}ms)  {}",
                                    tcp_start.elapsed().as_secs_f64() * 1000.0,
                                    e
                                );
                            }
                        }
                    }
                }
                Err(e) => {
                    println!(
                        "\x1b[31m✗\x1b[0m  ({:.1}ms)  {e}",
                        dns_start.elapsed().as_secs_f64() * 1000.0
                    );
                }
            }
        }
    }

    let client_start = Instant::now();
    let client = match mongodb::sync::Client::with_uri_str(&uri) {
        Ok(c) => {
            let dur = client_start.elapsed();
            println!("  client: \x1b[32m✓ created\x1b[0m  ({:.1}ms)", dur.as_secs_f64() * 1000.0);
            c
        }
        Err(e) => {
            let dur = client_start.elapsed();
            println!("  client: \x1b[31m✗ failed\x1b[0m  ({:.1}ms)  {e}", dur.as_secs_f64() * 1000.0);
            return false;
        }
    };

    let db = client.database(&cfg.database);
    let ping_start = Instant::now();
    match db.run_command(mongodb::bson::doc! { "ping": 1 }).run() {
        Ok(_) => {
            let dur = ping_start.elapsed();
            println!("  ping:   \x1b[32m✓ success\x1b[0m  ({:.1}ms)", dur.as_secs_f64() * 1000.0);
            true
        }
        Err(e) => {
            let dur = ping_start.elapsed();
            println!("  ping:   \x1b[31m✗ failed\x1b[0m  ({:.1}ms)  {e}", dur.as_secs_f64() * 1000.0);
            false
        }
    }
}

fn main() {
    if std::env::args().any(|a| a == "--help" || a == "-h") {
        println!(
"db_check — database connection diagnostic tool

USAGE:
    db_check.exe [CONFIG_PATH]

ARGUMENTS:
    CONFIG_PATH    Path to config.json (default: config.json)

OPTIONS:
    -h, --help     Print this help message and exit
");
        return;
    }
    let config_path = std::env::args().nth(1).unwrap_or_else(|| "config.json".to_string());
    let path = Path::new(&config_path);

    if !path.exists() {
        eprintln!("\x1b[31m✗ config file not found: {}\x1b[0m", config_path);
        std::process::exit(1);
    }

    let content = match std::fs::read_to_string(path) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("\x1b[31m✗ failed to read config: {e}\x1b[0m");
            std::process::exit(1);
        }
    };

    let cfg: Config = match serde_json::from_str(&content) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("\x1b[31m✗ failed to parse config: {e}\x1b[0m");
            std::process::exit(1);
        }
    };

    println!("database connection check");
    println!("{}", "-".repeat(48));
    println!("  backend: {}", cfg.database.backend);

    let ok = match cfg.database.backend.to_lowercase().as_str() {
        "sqlite" => check_sqlite(&cfg.database.sqlite),
        "mongodb" | "mongo" => check_mongodb(&cfg.database.mongodb),
        other => {
            eprintln!("\x1b[31m✗ unknown backend: {other}\x1b[0m");
            false
        }
    };

    println!("{}", "-".repeat(48));
    if ok {
        println!(" \x1b[32m✓ connection OK\x1b[0m");
        std::process::exit(0);
    } else {
        println!(" \x1b[31m✗ connection FAILED\x1b[0m");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flowdesk_common::config::SqliteConfig;

    #[test]
    fn extract_hosts_parses() {
        assert_eq!(
            extract_hosts("mongodb://localhost:27018"),
            (false, vec!["localhost:27018".to_string()])
        );
        assert_eq!(
            extract_hosts("mongodb://user@h1:27017,h2:27018/db?ssl=true"),
            (
                false,
                vec!["h1:27017".to_string(), "h2:27018".to_string()]
            )
        );
        assert_eq!(
            extract_hosts("mongodb://[::1]:27018/db"),
            (false, vec!["[::1]:27018".to_string()])
        );
        assert_eq!(
            extract_hosts("mongodb+srv://example.com/db?retryWrites=true"),
            (true, vec!["example.com".to_string()])
        );
    }

    #[test]
    fn split_host_port_keeps_ipv6_and_custom_port() {
        assert_eq!(split_host_port("localhost:27018"), ("localhost", 27018));
        assert_eq!(split_host_port("[::1]:27018"), ("::1", 27018));
        assert_eq!(split_host_port("[::1]"), ("::1", 27017));
        assert_eq!(split_host_port("example.com"), ("example.com", 27017));
    }

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "flowdesk-db-check-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn check_sqlite_missing_path_is_not_created() {
        let dir = temp_dir("missing");
        let path = dir.join("missing.sqlite");
        let cfg = SqliteConfig {
            path: path.to_string_lossy().into_owned(),
            table: "daily_stats".to_string(),
            backup: None,
        };
        assert!(!check_sqlite(&cfg));
        assert!(!path.exists(), "check_sqlite must not create the database file");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn check_sqlite_reads_existing_db() {
        let dir = temp_dir("existing");
        let path = dir.join("existing.sqlite");
        {
            let conn = rusqlite::Connection::open(&path).unwrap();
            conn.execute("CREATE TABLE daily_stats (day TEXT PRIMARY KEY)", [])
                .unwrap();
        }
        let cfg = SqliteConfig {
            path: path.to_string_lossy().into_owned(),
            table: "daily_stats".to_string(),
            backup: None,
        };
        assert!(check_sqlite(&cfg));
        let wrong_table = SqliteConfig {
            table: "other_table".to_string(),
            ..cfg.clone()
        };
        assert!(!check_sqlite(&wrong_table));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
