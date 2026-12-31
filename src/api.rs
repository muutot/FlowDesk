use std::collections::HashMap;
use std::convert::Infallible;
use std::net::IpAddr;
use std::sync::{
    atomic::{AtomicUsize, AtomicU64, Ordering},
    Arc,
};
use std::time::{Duration, Instant};

use axum::{
    extract::{DefaultBodyLimit, Query, Request, State},
    http::{HeaderMap, StatusCode},
    middleware::{self, Next},
    response::{
        sse::{Event, Sse},
        IntoResponse, Json, Response,
    },
    routing::{get, post},
    Router,
};
use chrono::NaiveDate;
use futures::stream::Stream;
use parking_lot::{Mutex, RwLock};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::sync::watch;
use tower_http::services::ServeDir;

use crate::{
    config::Config,
    data::MonitorData,
    database::{Database, ExportProgress, ImportMode},
    runtime::Runtime,
    tdebug, terror, tinfo,
};

mod guard;
mod export;
mod sse;
mod queries;
mod import;
mod routes;
#[cfg(test)]
mod tests;

#[allow(unused_imports)]
use guard::*;
#[allow(unused_imports)]
use export::*;
#[allow(unused_imports)]
use sse::*;
#[allow(unused_imports)]
use queries::*;
#[allow(unused_imports)]
use import::*;
#[allow(unused_imports)]
use routes::*;

pub use guard::is_loopback_host;
pub use export::ExportParams;
pub use queries::HistoryParams;
pub use import::ImportParams;
pub use routes::create_router;

/// Finished export sessions keep their channel as a short-lived tombstone so
/// polling and late SSE subscribers still observe the terminal `done` state.
const EXPORT_TOMBSTONE_TTL: Duration = Duration::from_secs(60);
/// Safety net for an active session whose completion guard was somehow lost:
/// age it out instead of leaking the entry forever.
const EXPORT_ACTIVE_TTL: Duration = Duration::from_secs(60 * 60);
const EXPORT_DONE: (u64, u64, bool) = (0, 0, true);

pub struct ExportSession {
    sender: watch::Sender<Option<(u64, u64, bool)>>,
    /// Keeping one receiver alive makes `watch::Sender::send` retain the latest
    /// progress even when no SSE client or polling request is attached yet.
    _receiver: watch::Receiver<Option<(u64, u64, bool)>>,
    done_at: Option<Instant>,
    /// Unique generation for this session entry. A finishing handler only
    /// marks the entry done when its own token still matches, so an older
    /// export reusing the same session id can never complete a newer one.
    token: u64,
    created_at: Instant,
}

static NEXT_EXPORT_SESSION_TOKEN: AtomicU64 = AtomicU64::new(1);

/// Per-session export progress channels. Key = session id,
/// value = sender plus completion tombstone timestamp.
type ExportSessions = Arc<RwLock<HashMap<String, ExportSession>>>;

#[derive(Clone)]
pub struct AppState {
    pub runtime: Arc<Runtime>,
    pub data: Arc<RwLock<MonitorData>>,
    pub db: Arc<Mutex<Database>>,
    pub change_tx: watch::Sender<()>,
    pub client_count: Arc<AtomicUsize>,
    pub export_sessions: ExportSessions,
}

fn prune_expired_sessions(sessions: &mut HashMap<String, ExportSession>, now: Instant) {
    sessions.retain(|_, session| match session.done_at {
        Some(done_at) => now.saturating_duration_since(done_at) < EXPORT_TOMBSTONE_TTL,
        None => now.saturating_duration_since(session.created_at) < EXPORT_ACTIVE_TTL,
    });
}

fn session_sender(
    sessions: &ExportSessions,
    sid: &str,
) -> Option<watch::Sender<Option<(u64, u64, bool)>>> {
    if sid.is_empty() {
        return None;
    }
    let mut map = sessions.write();
    prune_expired_sessions(&mut map, Instant::now());
    map.get(sid).map(|session| session.sender.clone())
}
