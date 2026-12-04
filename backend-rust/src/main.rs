use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{ConnectInfo, Request, State};
use axum::middleware::{from_fn, from_fn_with_state, Next};
use axum::response::Response;
use axum::routing::get;
use axum::Router;
use redis::aio::ConnectionManager;
use sqlx::postgres::PgPoolOptions;
use tower_http::catch_panic::CatchPanicLayer;
use tower_http::limit::RequestBodyLimitLayer;
use tower_http::services::ServeDir;

use basego::authcache::AuthCache;
use basego::config::Config;
use basego::ctx::client_ip;
use basego::middleware::{csrf, maintenance, rate_limit, security, xss};
use basego::response::success;
use basego::state::AppState;
use basego::storage::LocalStorage;
use basego::{activity_logs, auth, dev_tickets, files, menus, migrate, roles, seed, settings, users, APP_VERSION};

/// Bearer-token API that never reads cookies: exempt from CSRF/XSS rewriting.
const DEV_API_PREFIX: &[&str] = &["/api/v1/dev-api/"];

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into())).init();
    let cfg = Config::load();

    let cmd = std::env::args().nth(1);
    let db = match PgPoolOptions::new().max_connections(25).min_connections(1).connect(&cfg.database_url()).await {
        Ok(db) => db,
        Err(e) => {
            tracing::error!("failed to connect database: {e}");
            std::process::exit(1);
        }
    };
    match cmd.as_deref() {
        Some("migrate") => {
            if let Err(e) = migrate::run(&db).await {
                tracing::error!("migration failed: {e}");
                std::process::exit(1);
            }
            return;
        }
        Some("seed") => {
            if let Err(e) = seed::run(&db).await {
                tracing::error!("seed failed: {e}");
                std::process::exit(1);
            }
            return;
        }
        _ => {}
    }

    let rdb = match redis::Client::open(cfg.redis_url()) {
        Ok(c) => match ConnectionManager::new(c).await {
            Ok(m) => m,
            Err(e) => {
                tracing::error!("failed to connect redis: {e}");
                std::process::exit(1);
            }
        },
        Err(e) => {
            tracing::error!("invalid redis config: {e}");
            std::process::exit(1);
        }
    };
    activity_logs::start_worker(db.clone());

    let storage = Arc::new(LocalStorage::new(&cfg.storage_path, "/uploads", cfg.storage_max_size));
    // QC screenshots often show private data: served only via /api/v1/files.
    let private_storage = Arc::new(LocalStorage::new(&cfg.private_storage_path, "/api/v1/files", cfg.storage_max_size));
    let authz = AuthCache::new(db.clone(), cfg.authz_cache_ttl);
    let cfg = Arc::new(cfg);
    let st = AppState { db, rdb, cfg: cfg.clone(), authz, storage, private_storage };

    let api = Router::new()
        .route("/version", get(|| async { success(200, "ok", serde_json::json!({ "version": APP_VERSION })) }))
        .merge(auth::router(&st))
        .merge(users::router(&st))
        .merge(roles::router(&st))
        .merge(menus::router(&st))
        .merge(settings::router(&st))
        .merge(activity_logs::router(&st))
        .merge(files::router(&st))
        .merge(dev_tickets::router(&st));

    // Layers added last run first: recovery -> CORS -> security headers -> size
    // limit -> CSRF -> XSS -> maintenance -> API rate limit -> routes.
    let app = Router::new()
        .nest("/api/v1", api)
        .nest_service("/uploads", ServeDir::new(&cfg.storage_path))
        .with_state(st.clone())
        .layer(from_fn_with_state(st.clone(), api_rate_limit))
        .layer(from_fn_with_state(st.clone(), maintenance::maintenance_mode))
        .layer(from_fn_with_state(xss::XssCfg { skip_prefixes: DEV_API_PREFIX }, xss::xss_sanitizer))
        .layer(from_fn_with_state(csrf::CsrfCfg { secure: cfg.is_production(), skip_prefixes: DEV_API_PREFIX }, csrf::csrf))
        .layer(RequestBodyLimitLayer::new(10 << 20))
        .layer(from_fn(security::security_headers))
        .layer(security::cors(&cfg.frontend_url))
        .layer(CatchPanicLayer::new());

    let addr = format!("0.0.0.0:{}", cfg.app_port);
    let listener = match tokio::net::TcpListener::bind(&addr).await {
        Ok(l) => l,
        Err(e) => {
            tracing::error!("cannot bind {addr}: {e}");
            std::process::exit(1);
        }
    };
    tracing::info!("BaseGO backend listening on :{} (env={})", cfg.app_port, cfg.app_env);
    let served = axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).with_graceful_shutdown(shutdown_signal());
    if let Err(e) = served.await {
        tracing::error!("server failed: {e}");
    }
    // Persist audit entries still queued in memory.
    activity_logs::stop(Duration::from_secs(10)).await;
}

async fn api_rate_limit(State(st): State<AppState>, req: Request, next: Next) -> Response {
    let peer = req.extensions().get::<ConnectInfo<SocketAddr>>().map(|c| c.0);
    let ip = client_ip(req.headers(), peer, &st.cfg.trusted);
    if let Some(resp) = rate_limit::check(&st.rdb, "api", &ip, st.cfg.rate_limit_api, Duration::from_secs(60)).await {
        return resp;
    }
    next.run(req).await
}

async fn shutdown_signal() {
    let ctrl_c = async { let _ = tokio::signal::ctrl_c().await; };
    #[cfg(unix)]
    let term = async {
        if let Ok(mut s) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            s.recv().await;
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! { _ = ctrl_c => {}, _ = term => {} }
    tracing::info!("shutting down gracefully");
}
