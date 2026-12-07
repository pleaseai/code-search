//! Opt-in streamable HTTP transport for `csp mcp --http` (#144, semble#317).
//!
//! Serves the same [`CspMcpServer`] as the stdio transport, over MCP streamable
//! HTTP at `http://127.0.0.1:<port>/mcp`, so several agents can share one
//! process: one warm dense model and one in-memory index cache. Every HTTP
//! session gets a clone of a single server, and clones share its cache.
//!
//! The bind is loopback-only; rmcp's default `Host` allow-list (`localhost`,
//! `127.0.0.1`, `::1`) also rejects DNS-rebinding requests.

use std::convert::Infallible;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;

use anyhow::Result;
use http_body_util::combinators::BoxBody;
use hyper::body::{Bytes, Incoming};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use tower_service::Service;

use crate::mcp_server::{block_then_abandon, CspMcpServer};
use csp::types::ContentType;

/// Default `--port`, matching upstream semble.
pub const DEFAULT_PORT: u16 = 8000;

/// URL path the MCP endpoint is served at (upstream's default).
const MCP_PATH: &str = "/mcp";

/// Start the MCP server over streamable HTTP on `127.0.0.1:<port>` and block
/// until Ctrl-C or SIGTERM.
pub fn run_mcp_http(
    default_source: Option<String>,
    default_ref: Option<String>,
    content: Vec<ContentType>,
    port: u16,
) -> Result<()> {
    let rt = tokio::runtime::Runtime::new()?;
    // Abandon (not join) the runtime on exit, like stdio: a handler may be
    // mid index build on a worker, and shutdown must not wait for it.
    block_then_abandon(rt, async move {
        let listener = TcpListener::bind(bind_addr(port)).await?;
        eprintln!(
            "csp mcp: streamable HTTP on http://{}{MCP_PATH}",
            listener.local_addr()?
        );
        let ct = CancellationToken::new();
        let server = CspMcpServer::new(default_source, default_ref, content);
        let serving = tokio::spawn(serve(server, listener, ct.clone()));
        shutdown_signal().await;
        ct.cancel();
        serving.await?;
        Ok(())
    })
}

/// Accept connections on `listener` until `ct` is cancelled, serving every MCP
/// session from clones of `server` (so all sessions share its index cache).
pub(crate) async fn serve(server: CspMcpServer, listener: TcpListener, ct: CancellationToken) {
    let config = StreamableHttpServerConfig::default().with_cancellation_token(ct.child_token());
    let service = StreamableHttpService::new(
        move || Ok(server.clone()),
        Arc::new(LocalSessionManager::default()),
        config,
    );
    loop {
        let stream = tokio::select! {
            _ = ct.cancelled() => return,
            accepted = listener.accept() => match accepted {
                Ok((stream, _)) => stream,
                Err(e) => {
                    eprintln!("csp mcp: accept failed: {e}");
                    // Back off so a persistent error (e.g. EMFILE) can't spin.
                    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                    continue;
                }
            },
        };
        let service = service.clone();
        tokio::spawn(async move {
            let route = service_fn(move |req: Request<Incoming>| route(service.clone(), req));
            if let Err(e) = http1::Builder::new()
                .serve_connection(TokioIo::new(stream), route)
                .await
            {
                eprintln!("csp mcp: connection error: {e}");
            }
        });
    }
}

type McpService = StreamableHttpService<CspMcpServer, LocalSessionManager>;

/// Hand `/mcp` requests to the MCP service; anything else is a 404.
async fn route(
    mut service: McpService,
    req: Request<Incoming>,
) -> Result<Response<BoxBody<Bytes, Infallible>>, Infallible> {
    if req.uri().path() != MCP_PATH {
        let mut not_found = Response::new(BoxBody::default());
        *not_found.status_mut() = StatusCode::NOT_FOUND;
        return Ok(not_found);
    }
    service.call(req).await
}

/// Resolve on Ctrl-C, or on SIGTERM where signals exist.
async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut sig) => {
                sig.recv().await;
            }
            Err(_) => std::future::pending().await,
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {}
        _ = terminate => {}
    }
}

/// Socket address the server binds for `port` (loopback only).
fn bind_addr(port: u16) -> SocketAddr {
    SocketAddr::from((Ipv4Addr::LOCALHOST, port))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use csp::indexing::index::CspIndex;
    use csp::mcp::{DiskLoadOrBuild, LoadOrBuild};
    use rmcp::model::CallToolRequestParams;
    use rmcp::transport::StreamableHttpClientTransport;
    use rmcp::ServiceExt;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// Real on-disk build seam that counts in-memory cache misses.
    struct CountingSeam(Arc<AtomicUsize>);

    impl LoadOrBuild for CountingSeam {
        fn load_or_build(
            &self,
            source: &str,
            content: &[ContentType],
            git_ref: Option<&str>,
        ) -> Result<CspIndex, String> {
            self.0.fetch_add(1, Ordering::SeqCst);
            DiskLoadOrBuild.load_or_build(source, content, git_ref)
        }

        fn fingerprint(&self, source: &str, content: &[ContentType]) -> Option<String> {
            DiskLoadOrBuild.fingerprint(source, content)
        }
    }

    /// Open a fresh MCP session against `url` and call `search` once.
    async fn search_once(url: &str, repo: &str) -> serde_json::Value {
        let client =
            ().serve(StreamableHttpClientTransport::from_uri(url.to_string()))
                .await
                .expect("client connects over streamable HTTP");
        let args = serde_json::json!({ "query": "greet", "repo": repo, "top_k": 3 });
        let result = client
            .call_tool(
                CallToolRequestParams::new("search")
                    .with_arguments(args.as_object().unwrap().clone()),
            )
            .await
            .expect("search tool call succeeds");
        client.cancel().await.unwrap();
        let text = match &result.content[0].raw {
            rmcp::model::RawContent::Text(t) => t.text.clone(),
            _ => panic!("expected text content"),
        };
        serde_json::from_str(&text).unwrap()
    }

    #[test]
    fn binds_loopback_only() {
        assert!(bind_addr(DEFAULT_PORT).ip().is_loopback());
        assert_eq!(bind_addr(DEFAULT_PORT).port(), 8000);
    }

    #[test]
    fn port_requires_http() {
        use crate::{Cli, Command};
        use clap::Parser;

        let parse = |args: &[&str]| Cli::try_parse_from(args).map(|cli| cli.command);
        assert!(parse(&["csp", "mcp", "--port", "9000"]).is_err());
        assert!(matches!(
            parse(&["csp", "mcp", "--http", "--port", "9000"]).unwrap(),
            Command::Mcp {
                http: true,
                port: Some(9000),
                ..
            }
        ));
        assert!(matches!(
            parse(&["csp", "mcp"]).unwrap(),
            Command::Mcp {
                http: false,
                port: None,
                ..
            }
        ));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn http_sessions_share_one_warm_index_cache() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("sample.ts"),
            "export function greet(name: string) { return `hi ${name}` }\n",
        )
        .unwrap();
        let repo = dir.path().to_string_lossy().into_owned();

        let builds = Arc::new(AtomicUsize::new(0));
        let server = CspMcpServer::for_test(None, Box::new(CountingSeam(builds.clone())));
        let listener = TcpListener::bind(bind_addr(0)).await.unwrap();
        let url = format!("http://{}{MCP_PATH}", listener.local_addr().unwrap());
        let ct = CancellationToken::new();
        let serving = tokio::spawn(serve(server, listener, ct.clone()));

        // First client: cold cache, one build.
        let first = search_once(&url, &repo).await;
        let paths = |v: &serde_json::Value| -> Vec<String> {
            v["results"]
                .as_array()
                .expect("search returns results")
                .iter()
                .map(|r| r["file_path"].as_str().unwrap().to_string())
                .collect()
        };
        assert!(paths(&first).iter().any(|p| p.ends_with("sample.ts")));
        assert_eq!(builds.load(Ordering::SeqCst), 1);

        // Second client, separate MCP session: served from the warm cache.
        let second = search_once(&url, &repo).await;
        assert_eq!(paths(&second), paths(&first));
        assert_eq!(
            builds.load(Ordering::SeqCst),
            1,
            "second session rebuilt the index instead of sharing the cache"
        );

        ct.cancel();
        serving.await.unwrap();
    }

    #[tokio::test]
    async fn non_mcp_paths_are_not_found() {
        let server = CspMcpServer::for_test(None, Box::new(DiskLoadOrBuild));
        let listener = TcpListener::bind(bind_addr(0)).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let ct = CancellationToken::new();
        let serving = tokio::spawn(serve(server, listener, ct.clone()));

        let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
        stream
            .write_all(b"GET /other HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
            .await
            .unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).await.unwrap();
        assert!(response.starts_with("HTTP/1.1 404"), "{response}");

        ct.cancel();
        serving.await.unwrap();
    }
}
