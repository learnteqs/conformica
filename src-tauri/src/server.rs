//! Embedded loopback HTTP server (axum on Tauri's Tokio runtime).
//!
//! Phase 1 exposes only a health endpoint; the spec endpoints used by the
//! HTTP-based formats (xAPI/cmi5/AICC) land in Phase 2+. The server binds an
//! OS-assigned ephemeral port on `127.0.0.1` only and never a non-loopback
//! interface (FR-APP-02). The CORS layer for the webview origin also arrives
//! in Phase 2 ([ARCH] "the one wrinkle").

use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener};

use axum::{routing::get, Router};

/// Builds the application router. Phase 1: health only.
pub fn router() -> Router {
    Router::new().route("/health", get(health))
}

async fn health() -> &'static str {
    "ok"
}

/// Binds a TCP listener on a loopback address with an OS-assigned ephemeral
/// port. The listener is set non-blocking, ready to hand to Tokio.
pub fn bind_loopback() -> std::io::Result<TcpListener> {
    let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
    let listener = TcpListener::bind(addr)?;
    listener.set_nonblocking(true)?;
    Ok(listener)
}

/// Serves the router on the given listener until the process exits.
pub async fn serve(listener: TcpListener) -> std::io::Result<()> {
    let listener = tokio::net::TcpListener::from_std(listener)?;
    axum::serve(listener, router()).await
}

/// Reports whether a loopback `GET /health` returns `200 ok`.
pub async fn check_health(port: u16) -> bool {
    match http_get(port, "/health").await {
        Ok(response) => status_is(&response, 200) && response.contains("ok"),
        Err(_) => false,
    }
}

/// Minimal loopback HTTP/1.0 GET — enough to exercise the real bound socket
/// without pulling in a full HTTP client dependency. HTTP/1.0 with no
/// keep-alive means the server closes the connection after responding, so
/// `read_to_end` terminates.
async fn http_get(port: u16, path: &str) -> std::io::Result<String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port);
    let mut stream = tokio::net::TcpStream::connect(addr).await?;
    let request = format!("GET {path} HTTP/1.0\r\nHost: localhost\r\n\r\n");
    stream.write_all(request.as_bytes()).await?;
    let mut buf = Vec::new();
    stream.read_to_end(&mut buf).await?;
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

/// Whether the response's status line carries the given HTTP status code.
fn status_is(response: &str, code: u16) -> bool {
    let needle = format!(" {code}");
    response
        .lines()
        .next()
        .is_some_and(|line| line.contains(&needle))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn binds_loopback_and_health_is_200_ok() {
        let listener = bind_loopback().expect("bind loopback");
        let addr = listener.local_addr().expect("local addr");

        // FR-APP-02: the server must bind a loopback address only.
        assert!(
            addr.ip().is_loopback(),
            "bound non-loopback address: {addr}"
        );

        tokio::spawn(async move {
            let _ = serve(listener).await;
        });

        assert!(
            check_health(addr.port()).await,
            "GET /health should return 200 ok"
        );
    }

    #[tokio::test]
    async fn unknown_path_is_404() {
        // Proves we are not exposing a catch-all / the filesystem in Phase 1.
        let listener = bind_loopback().expect("bind loopback");
        let addr = listener.local_addr().expect("local addr");
        tokio::spawn(async move {
            let _ = serve(listener).await;
        });

        let response = http_get(addr.port(), "/not-a-route")
            .await
            .expect("request");
        assert!(
            status_is(&response, 404),
            "expected 404, got status line: {:?}",
            response.lines().next()
        );
    }
}
