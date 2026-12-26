use crate::player::PlayerController;
use axum::extract::{DefaultBodyLimit, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::middleware::{self, Next};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::stream::{self, Stream};
use serde_json::json;
use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;
use tokio_stream::wrappers::BroadcastStream;
use tokio_stream::StreamExt;
use tracing::{info, warn};
use ytmusic_core::ipc::{DaemonCommand, DAEMON_IPC_HOST, DAEMON_IPC_PORT, IPC_TOKEN_HEADER};
use ytmusic_core::secrets::constant_time_eq;

#[derive(Clone)]
struct ServerState {
    controller: Arc<PlayerController>,
    token: Arc<String>,
}

/// Rejects any request carrying a browser `Origin` header, validates the `Host` header
/// against loopback (defense-in-depth against DNS rebinding), and verifies the IPC token
/// in constant time. Runs as middleware BEFORE request bodies are parsed.
fn verify_ipc_request(headers: &HeaderMap, expected_token: &str) -> Result<(), StatusCode> {
    if headers.contains_key("origin") {
        warn!("Rejected localhost IPC request with browser Origin header");
        return Err(StatusCode::FORBIDDEN);
    }
    if let Some(host) = headers.get("host").and_then(|v| v.to_str().ok()) {
        let valid_host = host.eq_ignore_ascii_case(&format!("{DAEMON_IPC_HOST}:{DAEMON_IPC_PORT}"))
            || host.eq_ignore_ascii_case(&format!("localhost:{DAEMON_IPC_PORT}"));
        if !valid_host {
            warn!("Rejected localhost IPC request with unexpected Host header");
            return Err(StatusCode::FORBIDDEN);
        }
    }
    let Some(provided) = headers.get(IPC_TOKEN_HEADER).and_then(|v| v.to_str().ok()) else {
        return Err(StatusCode::UNAUTHORIZED);
    };
    if !constant_time_eq(provided.trim(), expected_token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    Ok(())
}

async fn ipc_auth_middleware(
    State(st): State<ServerState>,
    req: Request,
    next: Next,
) -> Response {
    if let Err(code) = verify_ipc_request(req.headers(), &st.token) {
        return code.into_response();
    }
    next.run(req).await
}

async fn get_status(State(st): State<ServerState>) -> Response {
    Json(st.controller.snapshot()).into_response()
}

async fn post_command(
    State(st): State<ServerState>,
    Json(cmd): Json<DaemonCommand>,
) -> Response {
    match st.controller.execute(cmd).await {
        Ok(()) => Json(st.controller.snapshot()).into_response(),
        Err(msg) => (StatusCode::BAD_GATEWAY, Json(json!({ "error": msg }))).into_response(),
    }
}

async fn get_events(
    State(st): State<ServerState>,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let initial = st.controller.snapshot();
    let rx_snap = st.controller.subscribe();
    let rx_pos = st.controller.subscribe_position();

    let initial_stream = stream::once(async move {
        let data = serde_json::to_string(&initial).unwrap_or_default();
        Ok::<Event, Infallible>(Event::default().data(data))
    });

    let controller_snap = st.controller.clone();
    let snap_stream = BroadcastStream::new(rx_snap).filter_map(move |msg| match msg {
        Ok(snap) => {
            let data = serde_json::to_string(&snap).unwrap_or_default();
            Some(Ok::<Event, Infallible>(Event::default().data(data)))
        }
        Err(_) => {
            // Catch up immediately on broadcast lag instead of dropping track/state changes
            let latest = controller_snap.snapshot();
            let data = serde_json::to_string(&latest).unwrap_or_default();
            Some(Ok::<Event, Infallible>(Event::default().data(data)))
        }
    });

    let pos_stream = BroadcastStream::new(rx_pos).filter_map(|msg| match msg {
        Ok(tick) => {
            let data = serde_json::to_string(&tick).unwrap_or_default();
            Some(Ok::<Event, Infallible>(
                Event::default().event("position").data(data),
            ))
        }
        Err(_) => None,
    });

    let merged = futures_util::stream::select(snap_stream, pos_stream);

    Sse::new(initial_stream.chain(merged))
        .keep_alive(KeepAlive::new().interval(Duration::from_secs(15)).text("ping"))
}

async fn get_progress_events(
    State(st): State<ServerState>,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let rx = st.controller.subscribe_progress();
    let live_stream = BroadcastStream::new(rx).filter_map(|msg| match msg {
        Ok(prog) => {
            let data = serde_json::to_string(&prog).unwrap_or_default();
            Some(Ok::<Event, Infallible>(Event::default().data(data)))
        }
        Err(_) => None,
    });

    Sse::new(live_stream)
        .keep_alive(KeepAlive::new().interval(Duration::from_secs(20)).text("ping"))
}

async fn get_current_artwork(State(st): State<ServerState>) -> Response {
    match st.controller.get_current_artwork().await {
        Some((bytes, ct)) => {
            let mut resp = Response::new(axum::body::Body::from(bytes));
            if let Ok(hv) = HeaderValue::from_str(&ct) {
                resp.headers_mut().insert("content-type", hv);
            }
            resp.headers_mut()
                .insert("cache-control", HeaderValue::from_static("no-cache"));
            resp
        }
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

pub async fn run_ipc_server(
    listener: tokio::net::TcpListener,
    controller: Arc<PlayerController>,
    token: String,
) -> anyhow::Result<()> {
    let state = ServerState {
        controller,
        token: Arc::new(token),
    };

    let app = Router::new()
        .route("/status", get(get_status))
        .route("/command", post(post_command))
        .route("/events", get(get_events))
        .route("/progress", get(get_progress_events))
        .route("/artwork/current", get(get_current_artwork))
        .layer(DefaultBodyLimit::max(4 * 1024 * 1024))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            ipc_auth_middleware,
        ))
        .with_state(state);

    if let Ok(addr) = listener.local_addr() {
        info!("YTM Desktop hardened localhost IPC listening on http://{addr}");
    }
    axum::serve(listener, app).await?;
    Ok(())
}
