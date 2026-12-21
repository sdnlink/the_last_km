use std::{convert::Infallible, net::SocketAddr, sync::Arc};

use auto_monitor_core::console_session::{CreateTask, ModuleUpdate, Session};
use axum::{
    extract::{DefaultBodyLimit, Json, Path, Request, State},
    http::{header, Method, StatusCode},
    middleware::{self, Next},
    response::{
        sse::{Event, KeepAlive, Sse},
        IntoResponse, Response,
    },
    routing::{get, post},
    Router,
};
use futures_util::stream::unfold;
use serde_json::Value;
use tokio::sync::broadcast;

#[derive(Clone)]
struct AppState {
    session: Arc<Session>,
    updates: broadcast::Sender<ModuleUpdate>,
}

pub fn router(
    address: SocketAddr,
    session: Arc<Session>,
    updates: broadcast::Sender<ModuleUpdate>,
) -> Router {
    let state = AppState { session, updates };
    Router::new()
        .route(
            "/favicon.svg",
            get(|| async {
                asset(
                    "image/svg+xml",
                    include_str!("../../../console/static/favicon.svg"),
                )
            }),
        )
        .route(
            "/",
            get(|| async { asset("text/html", include_str!("../../../web/index.html")) }),
        )
        .route(
            "/style.css",
            get(|| async { asset("text/css", include_str!("../../../web/style.css")) }),
        )
        .route(
            "/app.js",
            get(|| async { asset("text/javascript", include_str!("../../../web/app.js")) }),
        )
        .route(
            "/transport.js",
            get(|| async { asset("text/javascript", include_str!("../../../web/transport.js")) }),
        )
        .route(
            "/layout.js",
            get(|| async { asset("text/javascript", include_str!("../../../web/layout.js")) }),
        )
        .route(
            "/role-discovery.js",
            get(|| async {
                asset(
                    "text/javascript",
                    include_str!("../../../web/role-discovery.js"),
                )
            }),
        )
        .route(
            "/agent-ui.js",
            get(|| async { asset("text/javascript", include_str!("../../../web/agent-ui.js")) }),
        )
        .route(
            "/acceptance-ui.js",
            get(|| async {
                asset(
                    "text/javascript",
                    include_str!("../../../web/acceptance-ui.js"),
                )
            }),
        )
        .route(
            "/project-checks-ui.js",
            get(|| async {
                asset(
                    "text/javascript",
                    include_str!("../../../web/project-checks-ui.js"),
                )
            }),
        )
        .route(
            "/workspace-ui.js",
            get(|| async {
                asset(
                    "text/javascript",
                    include_str!("../../../web/workspace-ui.js"),
                )
            }),
        )
        .route(
            "/browser-ui.js",
            get(|| async {
                asset(
                    "text/javascript",
                    include_str!("../../../web/browser-ui.js"),
                )
            }),
        )
        .route(
            "/preview-ui.js",
            get(|| async {
                asset(
                    "text/javascript",
                    include_str!("../../../web/preview-ui.js"),
                )
            }),
        )
        .route(
            "/retention-ui.js",
            get(|| async {
                asset(
                    "text/javascript",
                    include_str!("../../../web/retention-ui.js"),
                )
            }),
        )
        .route(
            "/resource-ui.js",
            get(|| async {
                asset(
                    "text/javascript",
                    include_str!("../../../web/resource-ui.js"),
                )
            }),
        )
        .route(
            "/supervision-ui.js",
            get(|| async {
                asset(
                    "text/javascript",
                    include_str!("../../../web/supervision-ui.js"),
                )
            }),
        )
        .route(
            "/mcp-ui.js",
            get(|| async { asset("text/javascript", include_str!("../../../web/mcp-ui.js")) }),
        )
        .route(
            "/settings-ui.js",
            get(|| async {
                asset(
                    "text/javascript",
                    include_str!("../../../web/settings-ui.js"),
                )
            }),
        )
        .route(
            "/codex-auth-ui.js",
            get(|| async { asset("text/javascript", include_str!("../../../web/codex-auth-ui.js")) }),
        )
        .route(
            "/overview-ui.js",
            get(|| async {
                asset(
                    "text/javascript",
                    include_str!("../../../web/overview-ui.js"),
                )
            }),
        )
        .route(
            "/log-ui.js",
            get(|| async { asset("text/javascript", include_str!("../../../web/log-ui.js")) }),
        )
        .route(
            "/localization.js",
            get(|| async {
                asset(
                    "text/javascript",
                    include_str!("../../../web/localization.js"),
                )
            }),
        )
        .route(
            "/translations.js",
            get(|| async {
                asset(
                    "text/javascript",
                    include_str!("../../../console/static/translations.js"),
                )
            }),
        )
        .route(
            "/task-management-ui.js",
            get(|| async {
                asset(
                    "text/javascript",
                    include_str!("../../../web/task-management-ui.js"),
                )
            }),
        )
        .route(
            "/history-ui.js",
            get(|| async {
                asset(
                    "text/javascript",
                    include_str!("../../../web/history-ui.js"),
                )
            }),
        )
        .route(
            "/execution-ui.js",
            get(|| async {
                asset(
                    "text/javascript",
                    include_str!("../../../web/execution-ui.js"),
                )
            }),
        )
        .route("/api/health", get(|| async { Json(serde_json::json!({"status":"ready","pid":std::process::id(),"instance":std::env::var("AUTO_MONITOR_SERVICE_INSTANCE").unwrap_or_default()})) }))
        .route("/api/service/:action", post(service_operation))
        .route("/api/tasks", get(list_tasks).post(create_task))
        .route("/api/tasks/:task_id/:action", post(task_action))
        .route(
            "/api/tasks/:task_id/modules/:module_id/logs",
            get(module_logs),
        )
        .route("/api/events", get(module_events))
        .route("/api/modules/start", post(start_module))
        .route(
            "/api/tasks/:task_id/modules/:module_id/logs/:attempt/:stream",
            get(download_log),
        )
        .layer(DefaultBodyLimit::max(14 * 1024 * 1024))
        .route(
            "/api/tasks/:task_id/retry-report",
            post(retry_report).layer(DefaultBodyLimit::disable()),
        )
        .with_state(state)
        .layer(middleware::from_fn_with_state(
            address.to_string(),
            require_local_source,
        ))
}

async fn service_operation(
    State(state): State<AppState>,
    Path(action): Path<String>,
    Json(payload): Json<Value>,
) -> Response {
    // Native discovery and bounded version probes may block; keep SSE responsive.
    let result =
        tokio::task::spawn_blocking(move || state.session.service_operation(&action, payload))
            .await;
    match result {
        Ok(Ok(value)) => Json(value).into_response(),
        Ok(Err(error)) => (StatusCode::BAD_REQUEST, error).into_response(),
        Err(error) => (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()).into_response(),
    }
}

async fn list_tasks(State(state): State<AppState>) -> impl IntoResponse {
    (
        [(header::CACHE_CONTROL, "no-store")],
        Json(state.session.list_tasks()),
    )
}
async fn download_log(
    State(state): State<AppState>,
    Path((task, module, attempt, stream)): Path<(String, String, u64, String)>,
) -> Response {
    let path = match state.session.log_file(&task, &module, attempt, &stream) {
        Ok(path) => path,
        Err(error) => return (StatusCode::NOT_FOUND, error).into_response(),
    };
    let discarded = match auto_monitor_core::native_retention::dropped(&path) {
        Ok(n) => n,
        Err(error) => return (StatusCode::CONFLICT, error).into_response(),
    };
    match tokio::fs::File::open(path).await {
        Ok(file) => {
            let mut response =
                axum::body::Body::from_stream(tokio_util::io::ReaderStream::new(file))
                    .into_response();
            response.headers_mut().insert(
                header::CONTENT_TYPE,
                "application/octet-stream".parse().unwrap(),
            );
            response
                .headers_mut()
                .insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
            response.headers_mut().insert(
                "x-auto-monitor-discarded-bytes",
                discarded.to_string().parse().unwrap(),
            );
            response.headers_mut().insert(
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{attempt}-{stream}.log\"")
                    .parse()
                    .unwrap(),
            );
            response
        }
        Err(error) => (StatusCode::NOT_FOUND, error.to_string()).into_response(),
    }
}

async fn create_task(State(state): State<AppState>, Json(payload): Json<Value>) -> Response {
    let input: CreateTask = match serde_json::from_value(payload) {
        Ok(input) => input,
        Err(error) => return (StatusCode::BAD_REQUEST, error.to_string()).into_response(),
    };
    match state.session.create_task(input) {
        Ok(task) => (StatusCode::CREATED, Json(task)).into_response(),
        Err(error) => (StatusCode::BAD_REQUEST, error).into_response(),
    }
}

// AM-CONTRACT AM-RPT: 保存当前任务的报告修正，由同一任务操作校验绑定与格式。
async fn retry_report(
    State(state): State<AppState>,
    Path(task_id): Path<String>,
    Json(payload): Json<Value>,
) -> Response {
    task_action(State(state), Path((task_id, "retry-report".into())), Json(payload)).await
}

async fn task_action(
    State(state): State<AppState>,
    Path((task_id, action)): Path<(String, String)>,
    Json(payload): Json<Value>,
) -> Response {
    if !["start", "resume", "pause", "stop"].contains(&action.as_str()) {
        return match state.session.task_operation(&task_id, &action, payload) {
            Ok(result) => Json(result).into_response(),
            Err(error) => (StatusCode::CONFLICT, error).into_response(),
        };
    }
    if payload != serde_json::json!({}) {
        return (StatusCode::BAD_REQUEST, "expected an empty JSON object").into_response();
    }
    let result = match action.as_str() {
        "start" | "resume" => {
            let sender = state.updates.clone();
            state
                .session
                .start_task(&task_id, move |event| {
                    let _ = sender.send(event);
                })
                .map(|_| ())
        }
        "pause" | "stop" => state.session.control_task(&task_id, &action),
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    match result {
        Ok(()) => StatusCode::ACCEPTED.into_response(),
        Err(error) => (StatusCode::CONFLICT, error).into_response(),
    }
}

async fn module_logs(
    State(state): State<AppState>,
    Path((task_id, module_id)): Path<(String, String)>,
) -> Response {
    match state.session.module_logs(&task_id, &module_id) {
        Ok(logs) => ([(header::CACHE_CONTROL, "no-store")], Json(logs)).into_response(),
        Err(error) => (StatusCode::NOT_FOUND, error).into_response(),
    }
}

async fn start_module(State(state): State<AppState>, Json(payload): Json<Value>) -> Response {
    let Some(object) = payload.as_object() else {
        return (StatusCode::BAD_REQUEST, "expected taskId and moduleId").into_response();
    };
    if object.len() != 2 {
        return (
            StatusCode::BAD_REQUEST,
            "only taskId and moduleId are accepted",
        )
            .into_response();
    }
    let (Some(task_id), Some(module_id)) = (
        object.get("taskId").and_then(Value::as_str),
        object.get("moduleId").and_then(Value::as_str),
    ) else {
        return (
            StatusCode::BAD_REQUEST,
            "taskId and moduleId must be strings",
        )
            .into_response();
    };

    let sender = state.updates.clone();
    match state
        .session
        .start_module(task_id, module_id, move |update| {
            let _ = sender.send(update);
        }) {
        Ok(_) => (StatusCode::ACCEPTED, "module started").into_response(),
        Err(error)
            if error.starts_with("unknown task:") || error.starts_with("unknown module:") =>
        {
            (StatusCode::NOT_FOUND, error).into_response()
        }
        Err(error) if error.starts_with("module has no registered command:") => {
            (StatusCode::CONFLICT, error).into_response()
        }
        Err(error) => (StatusCode::CONFLICT, error).into_response(),
    }
}

async fn module_events(State(state): State<AppState>) -> impl IntoResponse {
    let receiver = state.updates.subscribe();
    let stream = unfold(
        (receiver, state.session),
        |(mut receiver, session)| async move {
            loop {
                if session.is_shutting_down() {
                    return None;
                }
                let received = tokio::select! {
                    received=receiver.recv()=>received,
                    _=tokio::time::sleep(std::time::Duration::from_millis(200))=>continue,
                };
                match received {
                    Ok(update) => {
                        if let Ok(event) = Event::default().json_data(update) {
                            return Some((Ok::<Event, Infallible>(event), (receiver, session)));
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => return None,
                }
            }
        },
    );
    Sse::new(stream).keep_alive(KeepAlive::default())
}

fn asset(content_type: &'static str, body: &'static str) -> impl IntoResponse {
    (
        [(
            header::CONTENT_TYPE,
            format!("{content_type}; charset=utf-8"),
        )],
        body,
    )
}

async fn require_local_source(
    State(authority): State<String>,
    request: Request,
    next: Next,
) -> Response {
    let host = request
        .headers()
        .get(header::HOST)
        .and_then(|value| value.to_str().ok());
    if host != Some(authority.as_str()) {
        return (
            StatusCode::BAD_REQUEST,
            "Expected the loopback address shown at startup",
        )
            .into_response();
    }
    if request.method() == Method::POST {
        let expected_origin = format!("http://{authority}");
        let origin = request
            .headers()
            .get(header::ORIGIN)
            .and_then(|value| value.to_str().ok());
        if origin != Some(expected_origin.as_str()) {
            return (
                StatusCode::FORBIDDEN,
                "request source is not this local page",
            )
                .into_response();
        }
        let is_json = request
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.split(';').next() == Some("application/json"));
        if !is_json {
            return (
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                "application/json required",
            )
                .into_response();
        }
    }
    next.run(request).await
}
