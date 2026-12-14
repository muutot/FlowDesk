//! Optional compatibility API service. The default application is Tauri.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use flowdesk::{
    api::{self, AppState},
    runtime::Runtime,
};
use parking_lot::RwLock;
use std::{collections::HashMap, sync::Arc};
#[tokio::main]
async fn main() {
    if std::env::args().any(|a| a == "--help" || a == "-h") {
        println!("Optional localhost API service. Use npm start for the Tauri desktop app.");
        return;
    }
    #[cfg(windows)]
    unsafe {
        windows_sys::Win32::System::Console::AttachConsole(
            windows_sys::Win32::System::Console::ATTACH_PARENT_PROCESS,
        );
    }
    let rt = Runtime::start(std::env::current_dir().expect("working directory unavailable"))
        .await
        .expect("collector startup failed");
    let state = AppState {
        runtime: rt.clone(),
        data: rt.data.clone(),
        db: rt.db.clone(),
        change_tx: rt.change_tx.clone(),
        client_count: rt.client_count.clone(),
        export_sessions: Arc::new(RwLock::new(HashMap::new())),
    };
    let addr = format!("{}:{}", rt.config.host, rt.config.port);
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .expect("API port unavailable");
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, api::create_router(state)).await;
    });
    let _ = tokio::signal::ctrl_c().await;
    server.abort();
    rt.stop().await.expect("final save failed");
    if let Err(error) = flowdesk::log::flush_logs() {
        eprintln!("日志刷新失败: {error}");
    }
}
