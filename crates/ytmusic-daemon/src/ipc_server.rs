use crate::player::PlayerController;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::stream::{self, Stream};
use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use ytmusic_core::ipc::{
    DaemonCommand, DAEMON_IPC_HOST, DAEMON_IPC_PORT, IPC_TOKEN_HEADER,
};
use ytmusic_core::secrets::constant_time_eq;
use tokio_stream::wrappers::BroadcastStream;
use tokio_stream::StreamExt;
use tracing::{info, warn};

#[derive(Clone)]
struct ServerState {
    controller: Arc<PlayerController>,
    token: Arc<String>,
}

/// Rejects any request carrying a browser `Origin` header, validates the `Host` header
/// against loopback (defense-in-depth against DNS rebinding), and verifies the IPC token
/// in constant time.
fn verify_ipc_request(headers: &HeaderMap, expected_token: &str) -> Result<(), StatusCode> {
    if headers.contains_key("origin") {
        warn!("Rejected localhost IPC request with browser Origin header");
        return Err(StatusCode::FORBIDDEN);
    }
    if let Some(host) = headers.get("host").and_then(|v| v.to_str().ok()) {
        let valid_host = host.eq_ignore_ascii_case(&format!("{DAEMON_IPC_HOST}:{DAEMON_IPC_PORT}"))
            || host.eq_ignore_ascii_case(&format!("localhost:{DAEMON_IPC_PORT}"));
        if !valid_host {
            warn!("Rejected localhost IPC request with unexpected Host header: {host}");
            return Err(StatusCode::FORBIDDEN);
        }
    }
    let Some(provided) = headers
        .get(IPC_TOKEN_HEADER)
        
        .and_then(|v| v.to_str().ok())
    else {
        return Err(StatusCode::UNAUTHORIZED);
    };
    if !constant_time_eq(provided.trim(), expected_token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    Ok(())
}

async fn get_status(State(st): State<ServerState>, headers: HeaderMap) -> Response {
    if let Err(code) = verify_ipc_request(&headers, &st.token) {
        return code.into_response();
    }
    Json(st.controller.snapshot()).into_response()
}

async fn post_command(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(cmd): Json<DaemonCommand>,
) -> Response {
    if let Err(code) = verify_ipc_request(&headers, &st.token) {
        return code.into_response();
    }
    st.controller.execute(cmd).await;
    Json(st.controller.snapshot()).into_response()
}

async fn get_events(
    State(st): State<ServerState>,
    headers: HeaderMap,
) -> Result<Sse<impl Stream<Item = Result<Event, Infallible>>>, StatusCode> {
    verify_ipc_request(&headers, &st.token)?;

    let initial = st.controller.snapshot();
    let rx = st.controller.subscribe();

    let initial_stream = stream::once(async move {
        let data = serde_json::to_string(&initial).unwrap_or_default();
        Ok::<Event, Infallible>(Event::default().data(data))
    });

    let live_stream = BroadcastStream::new(rx).filter_map(|msg| match msg {
        Ok(snap) => {
            let data = serde_json::to_string(&snap).unwrap_or_default();
            Some(Ok::<Event, Infallible>(Event::default().data(data)))
        }
        Err(_) => None,
    });

    Ok(Sse::new(initial_stream.chain(live_stream))
        .keep_alive(KeepAlive::new().interval(Duration::from_secs(15)).text("ping")))
}

async fn get_progress_events(
    State(st): State<ServerState>,
    headers: HeaderMap,
) -> Result<Sse<impl Stream<Item = Result<Event, Infallible>>>, StatusCode> {
    verify_ipc_request(&headers, &st.token)?;

    let rx = st.controller.subscribe_progress();
    let live_stream = BroadcastStream::new(rx).filter_map(|msg| match msg {
        Ok(prog) => {
            let data = serde_json::to_string(&prog).unwrap_or_default();
            Some(Ok::<Event, Infallible>(Event::default().data(data)))
        }
        Err(_) => None,
    });

    Ok(Sse::new(live_stream)
        .keep_alive(KeepAlive::new().interval(Duration::from_secs(20)).text("ping")))
}

async fn get_current_artwork(State(st): State<ServerState>, headers: HeaderMap) -> Response {
    if let Err(code) = verify_ipc_request(&headers, &st.token) {
        return code.into_response();
    }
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
        .with_state(state);

    let addr: SocketAddr = format!("{DAEMON_IPC_HOST}:{DAEMON_IPC_PORT}").parse()?;
    let listener = tokio::net::TcpListener::bind(addr).await?;
    info!("YTM Desktop hardened localhost IPC listening on http://{addr}");
    axum::serve(listener, app).await?;
    Ok(())
}
