//! Prometheus metrics: HTTP request rate, errors and latency per ROUTE, and the process (CPU, memory, fds).
//!
//! Served on its own port (`METRICS_PORT`, default 9464, 0 disables it), never on the API ports: those are
//! routed to the internet by the ingress, and metrics are not for the internet. The pod is scraped through its
//! `prometheus.io/*` annotations.
//!
//! The `route` label is the route TEMPLATE (`/items/{id}`), never the raw URL: a label per URL would be one
//! series per identifier. A request no route handled is `unmatched`.

use std::{net::SocketAddr, sync::OnceLock, time::Instant};

use axum::{
    extract::{MatchedPath, Request},
    http::{header, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    routing::get,
    Router,
};
use prometheus::{register_histogram_vec, register_int_gauge, Encoder, HistogramVec, IntGauge, TextEncoder};
use tokio::net::TcpListener;

struct Metrics {
    duration: HistogramVec,
    in_flight: IntGauge,
}

fn metrics() -> &'static Metrics {
    static METRICS: OnceLock<Metrics> = OnceLock::new();
    METRICS.get_or_init(|| Metrics {
        duration: register_histogram_vec!(
            "http_server_request_duration_seconds",
            "Duration of HTTP requests handled by the API, by method, route template and status code.",
            &["method", "route", "status"],
            vec![0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0]
        )
        .expect("register http_server_request_duration_seconds"),
        in_flight: register_int_gauge!(
            "http_server_requests_in_flight",
            "HTTP requests currently being handled."
        )
        .expect("register http_server_requests_in_flight"),
    })
}

/// Times every request. Add it with `.layer(axum::middleware::from_fn(metrics::track))` on the router, after its routes
/// (`Router::layer` runs after the routing, which is what makes the matched path available).
pub async fn track(req: Request, next: Next) -> Response {
    let m = metrics();
    let method = req.method().as_str().to_owned();
    let route = req
        .extensions()
        .get::<MatchedPath>()
        .map_or_else(|| "unmatched".to_owned(), |p| p.as_str().to_owned());
    let start = Instant::now();
    m.in_flight.inc();
    let response = next.run(req).await;
    m.in_flight.dec();
    m.duration
        .with_label_values(&[&method, &route, response.status().as_str()])
        .observe(start.elapsed().as_secs_f64());
    response
}

async fn render() -> impl IntoResponse {
    let mut buf = Vec::new();
    let encoder = TextEncoder::new();
    match encoder.encode(&prometheus::gather(), &mut buf) {
        Ok(()) => ([(header::CONTENT_TYPE, encoder.format_type().to_owned())], buf).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

/// Starts the metrics server in the background (`/metrics` only). `METRICS_PORT=0` turns it off.
pub fn serve() {
    let port: u16 = std::env::var("METRICS_PORT").ok().and_then(|v| v.parse().ok()).unwrap_or(9464);
    if port == 0 {
        return;
    }
    metrics(); // register at start, so the first scrape already has the series' help
    tokio::spawn(async move {
        let addr = SocketAddr::from(([0, 0, 0, 0], port));
        match TcpListener::bind(addr).await {
            Ok(listener) => {
                tracing::info!("metrics listening on http://{addr}/metrics");
                let app = Router::new().route("/metrics", get(render));
                if let Err(e) = axum::serve(listener, app).await {
                    tracing::error!("metrics server error: {e}");
                }
            }
            Err(e) => tracing::error!("metrics server cannot bind {addr}: {e}"),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::Request as HttpRequest, middleware::from_fn, routing::get};
    use tower::util::ServiceExt;

    async fn hit(app: &Router, uri: &str) -> StatusCode {
        app.clone()
            .oneshot(HttpRequest::builder().uri(uri).body(Body::empty()).unwrap())
            .await
            .unwrap()
            .status()
    }

    fn count(route: &str, status: &str) -> u64 {
        let families = prometheus::gather();
        let Some(f) = families.iter().find(|f| f.get_name() == "http_server_request_duration_seconds") else { return 0 };
        f.get_metric()
            .iter()
            .filter(|m| {
                let l = |n: &str| m.get_label().iter().find(|x| x.get_name() == n).map(|x| x.get_value().to_owned());
                l("route").as_deref() == Some(route) && l("status").as_deref() == Some(status)
            })
            .map(|m| m.get_histogram().get_sample_count())
            .sum()
    }

    #[tokio::test]
    async fn requests_are_counted_by_route_template_not_by_url() {
        let app = Router::new()
            .route("/metrics-test/{id}", get(|| async { "ok" }))
            .route("/metrics-test-boom", get(|| async { StatusCode::INTERNAL_SERVER_ERROR }))
            .layer(from_fn(track));

        for id in ["a1", "b22", "c333"] {
            assert_eq!(hit(&app, &format!("/metrics-test/{id}")).await, StatusCode::OK);
        }
        assert_eq!(hit(&app, "/metrics-test-boom").await, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(hit(&app, "/nowhere/12345").await, StatusCode::NOT_FOUND);

        assert_eq!(count("/metrics-test/{id}", "200"), 3, "three ids, ONE series");
        assert_eq!(count("/metrics-test-boom", "500"), 1);
        assert!(count("unmatched", "404") >= 1);
        assert_eq!(metrics().in_flight.get(), 0);
    }
}
