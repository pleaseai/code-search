//! Opt-in streamable HTTP transport for `csp mcp --http` (#144, semble#317).
//!
//! Serves the same [`CspMcpServer`] as the stdio transport, over MCP streamable
//! HTTP at `http://127.0.0.1:<port>/mcp`, so several agents can share one
//! process: one warm dense model and one in-memory index cache. Every HTTP
//! session gets a clone of a single server, and clones share its cache.
//!
//! The bind is loopback-only; rmcp's default `Host` allow-list (`localhost`,
//! `127.0.0.1`, `::1`) also rejects DNS-rebinding requests. Loopback does not
//! identify the caller, though: on a shared machine any local account can
//! connect. So every request must carry `Authorization: Bearer <token>`, with
//! the token from [`TOKEN_ENV`], from the file named by [`TOKEN_FILE_ENV`]
//! (re-read when it changes, so the token rotates without a restart), or
//! generated at startup.

mod token;

use std::convert::Infallible;
use std::future::Future;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;

use anyhow::{bail, Context, Result};
use http_body_util::combinators::BoxBody;
use hyper::body::{Bytes, Incoming};
use hyper::header::{HeaderValue, AUTHORIZATION, WWW_AUTHENTICATE};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
use tower_service::Service;

use crate::mcp_server::{block_then_abandon, CspMcpServer};
use csp::types::ContentType;
use token::{resolve_token, TokenOrigin, TokenSource};
pub use token::{TOKEN_ENV, TOKEN_FILE_ENV};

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
    let (token, origin) = resolve_token(
        std::env::var(TOKEN_ENV).ok(),
        std::env::var(TOKEN_FILE_ENV).ok(),
    )?;
    let rt = tokio::runtime::Runtime::new()?;
    // Abandon (not join) the runtime on exit, like stdio: a handler may be
    // mid index build on a worker, and shutdown must not wait for it.
    block_then_abandon(rt, async move {
        let listener = TcpListener::bind(bind_addr(port)).await?;
        eprintln!(
            "csp mcp: streamable HTTP on http://{}{MCP_PATH}",
            listener.local_addr()?
        );
        match &origin {
            TokenOrigin::Generated => eprintln!(
                "csp mcp: neither {TOKEN_ENV} nor {TOKEN_FILE_ENV} is set; send `Authorization: Bearer <token>` with this generated token:\n{}",
                token.current()
            ),
            TokenOrigin::File(path) => eprintln!(
                "csp mcp: bearer token from {}; rewrite the file to rotate it",
                path.display()
            ),
            TokenOrigin::Env => {}
        }
        let ct = CancellationToken::new();
        let server = CspMcpServer::new(default_source, default_ref, content);
        let serving = tokio::spawn(serve(server, listener, ct.clone(), token));
        supervise(serving, shutdown_signal(), ct).await
    })
}

/// Wait for `shutdown`, then cancel the accept loop and let it finish. `serve`
/// only returns once cancelled, so if it finishes first the loop died (e.g.
/// panicked): fail fast instead of hanging until a signal.
async fn supervise(
    mut serving: JoinHandle<()>,
    shutdown: impl Future<Output = ()>,
    ct: CancellationToken,
) -> Result<()> {
    tokio::select! {
        _ = shutdown => {
            ct.cancel();
            serving.await.context("csp mcp: HTTP accept loop panicked")?;
            Ok(())
        }
        finished = &mut serving => {
            finished.context("csp mcp: HTTP accept loop panicked")?;
            bail!("csp mcp: HTTP accept loop stopped unexpectedly")
        }
    }
}

/// Accept connections on `listener` until `ct` is cancelled, serving every MCP
/// session from clones of `server` (so all sessions share its index cache).
/// Requests without `Authorization: Bearer <token>` are rejected, checked
/// against the token `token` holds when each request arrives.
pub(crate) async fn serve(
    server: CspMcpServer,
    listener: TcpListener,
    ct: CancellationToken,
    token: TokenSource,
) {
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
        let token = token.clone();
        tokio::spawn(async move {
            let route = service_fn(move |req: Request<Incoming>| {
                route(service.clone(), token.clone(), req)
            });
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

/// Reject unauthenticated requests (401), hand `/mcp` to the MCP service, and
/// 404 everything else.
async fn route(
    mut service: McpService,
    token: TokenSource,
    req: Request<Incoming>,
) -> Result<Response<BoxBody<Bytes, Infallible>>, Infallible> {
    if !authorized(&req, &token.current()) {
        let mut unauthorized = empty(StatusCode::UNAUTHORIZED);
        unauthorized
            .headers_mut()
            .insert(WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
        return Ok(unauthorized);
    }
    if req.uri().path() != MCP_PATH {
        return Ok(empty(StatusCode::NOT_FOUND));
    }
    service.call(req).await
}

/// Whether `req` carries `Authorization: Bearer <token>`.
fn authorized<B>(req: &Request<B>, token: &str) -> bool {
    req.headers()
        .get(AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .is_some_and(|got| constant_time_eq(got.as_bytes(), token.as_bytes()))
}

/// Compares fixed-size SHA-256 digests of both inputs, so there is no length
/// short-circuit (the token's length doesn't leak) and the comparison doesn't
/// stop at the first differing byte. Hashing cost still scales with input length.
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    use sha2::{Digest, Sha256};
    let (a, b) = (Sha256::digest(a), Sha256::digest(b));
    // `black_box` keeps the optimizer from turning the fold into an early exit.
    let diff = a
        .iter()
        .zip(b.iter())
        .fold(0u8, |acc, (x, y)| std::hint::black_box(acc | (x ^ y)));
    diff == 0
}

fn empty(status: StatusCode) -> Response<BoxBody<Bytes, Infallible>> {
    let mut response = Response::new(BoxBody::default());
    *response.status_mut() = status;
    response
}

/// Resolve on Ctrl-C, or on SIGTERM where signals exist. A handler that cannot
/// be installed never resolves, so it can't fake a shutdown request.
async fn shutdown_signal() {
    let ctrl_c = async {
        if let Err(e) = tokio::signal::ctrl_c().await {
            eprintln!("csp mcp: Ctrl-C handler unavailable: {e}");
            std::future::pending::<()>().await;
        }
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
    use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
    use rmcp::transport::StreamableHttpClientTransport;
    use rmcp::ServiceExt;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// Real on-disk build seam that counts in-memory cache misses. `disk`
    /// caches under a temp home so the test leaves `~/.csp/index` untouched.
    struct CountingSeam {
        builds: Arc<AtomicUsize>,
        disk: DiskLoadOrBuild,
    }

    impl LoadOrBuild for CountingSeam {
        fn load_or_build(
            &self,
            source: &str,
            content: &[ContentType],
            git_ref: Option<&str>,
        ) -> Result<CspIndex, String> {
            self.builds.fetch_add(1, Ordering::SeqCst);
            self.disk.load_or_build(source, content, git_ref)
        }

        fn fingerprint(&self, source: &str, content: &[ContentType]) -> Option<String> {
            self.disk.fingerprint(source, content)
        }
    }

    const TOKEN: &str = "test-token";

    /// Start `serve` on an ephemeral loopback port with [`TOKEN`].
    async fn start(server: CspMcpServer) -> (SocketAddr, CancellationToken, JoinHandle<()>) {
        start_with(server, TOKEN.into()).await
    }

    /// Start `serve` on an ephemeral loopback port checking `token`.
    async fn start_with(
        server: CspMcpServer,
        token: TokenSource,
    ) -> (SocketAddr, CancellationToken, JoinHandle<()>) {
        let listener = TcpListener::bind(bind_addr(0)).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let ct = CancellationToken::new();
        let serving = tokio::spawn(serve(server, listener, ct.clone(), token));
        (addr, ct, serving)
    }

    /// Send one raw HTTP/1.1 request and return the full response text.
    async fn raw_request(addr: SocketAddr, path: &str, auth: Option<&str>) -> String {
        let auth = auth
            .map(|a| format!("Authorization: {a}\r\n"))
            .unwrap_or_default();
        let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
        let request =
            format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n{auth}Connection: close\r\n\r\n");
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).await.unwrap();
        response
    }

    /// Open a fresh MCP session against `url` and call `search` once.
    async fn search_once(url: &str, repo: &str) -> serde_json::Value {
        let config =
            StreamableHttpClientTransportConfig::with_uri(url.to_string()).auth_header(TOKEN);
        let client =
            ().serve(StreamableHttpClientTransport::from_config(config))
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

        let cache_home = tempfile::tempdir().unwrap();
        let builds = Arc::new(AtomicUsize::new(0));
        let seam = CountingSeam {
            builds: builds.clone(),
            disk: DiskLoadOrBuild::with_base_dir(cache_home.path()),
        };
        let server = CspMcpServer::for_test(None, Box::new(seam));
        let (addr, ct, serving) = start(server).await;
        let url = format!("http://{addr}{MCP_PATH}");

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
    async fn requests_without_the_token_are_unauthorized() {
        let server = CspMcpServer::for_test(None, Box::new(DiskLoadOrBuild::default()));
        let (addr, ct, serving) = start(server).await;

        for auth in [None, Some("Bearer wrong-token"), Some("test-token")] {
            let response = raw_request(addr, MCP_PATH, auth).await;
            assert!(response.starts_with("HTTP/1.1 401"), "{auth:?}: {response}");
            assert!(
                response
                    .to_ascii_lowercase()
                    .contains("www-authenticate: bearer"),
                "{response}"
            );
        }

        ct.cancel();
        serving.await.unwrap();
    }

    /// #154: rewriting the token file rotates the token in the running server.
    #[tokio::test]
    async fn a_rotated_token_file_takes_effect_without_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("token");
        let rotate = |contents: &str| {
            let tmp = dir.path().join("token.tmp");
            std::fs::write(&tmp, contents).unwrap();
            std::fs::rename(&tmp, &path).unwrap();
        };
        std::fs::write(&path, "old-token\n").unwrap();
        let (token, _) = resolve_token(None, Some(path.to_string_lossy().into_owned())).unwrap();
        let server = CspMcpServer::for_test(None, Box::new(DiskLoadOrBuild::default()));
        let (addr, ct, serving) = start_with(server, token).await;
        let status = |auth: &'static str| async move {
            let response = raw_request(addr, MCP_PATH, Some(auth)).await;
            response.lines().next().unwrap_or_default().to_string()
        };
        let unauthorized = "HTTP/1.1 401 Unauthorized";

        assert_ne!(status("Bearer old-token").await, unauthorized);
        assert_eq!(status("Bearer new-token").await, unauthorized);

        rotate("new-token\n");
        assert_eq!(status("Bearer old-token").await, unauthorized);
        assert_ne!(status("Bearer new-token").await, unauthorized);

        // A broken rewrite keeps the last good token.
        rotate("");
        assert_ne!(status("Bearer new-token").await, unauthorized);

        ct.cancel();
        serving.await.unwrap();
    }

    #[tokio::test]
    async fn non_mcp_paths_are_not_found() {
        let server = CspMcpServer::for_test(None, Box::new(DiskLoadOrBuild::default()));
        let (addr, ct, serving) = start(server).await;

        let response = raw_request(addr, "/other", Some("Bearer test-token")).await;
        assert!(response.starts_with("HTTP/1.1 404"), "{response}");

        ct.cancel();
        serving.await.unwrap();
    }

    #[test]
    fn constant_time_eq_matches_only_identical_bytes() {
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b"abcd"));
        assert!(!constant_time_eq(b"", b"abc"));
        assert!(constant_time_eq(b"", b""));
    }

    #[tokio::test]
    async fn supervise_fails_fast_when_the_accept_loop_dies() {
        let serving = tokio::spawn(async { panic!("accept loop died") });
        let result = supervise(serving, std::future::pending(), CancellationToken::new()).await;
        let err = result.expect_err("a dead accept loop must not wait for a signal");
        assert!(err.to_string().contains("accept loop panicked"), "{err:#}");
    }

    #[tokio::test]
    async fn supervise_cancels_the_loop_on_shutdown() {
        let ct = CancellationToken::new();
        let loop_ct = ct.clone();
        let serving = tokio::spawn(async move { loop_ct.cancelled().await });
        supervise(serving, async {}, ct.clone()).await.unwrap();
        assert!(ct.is_cancelled());
    }
}
