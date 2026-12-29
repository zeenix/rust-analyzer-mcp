//! Tests for serving MCP over streams other than stdin and stdout.
//!
//! These have a test binary of their own because one of them inspects the signal handlers of the
//! whole process, which must not contain any that other tests installed.

use anyhow::Result;
use rust_analyzer_mcp::RustAnalyzerMCPServer;
use serde_json::{json, Value};
use std::time::Duration;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, DuplexStream},
    task::JoinHandle,
    time::timeout,
};

/// How long the server gets to react; none of these requests starts rust-analyzer.
const TIMEOUT: Duration = Duration::from_secs(30);

#[tokio::test]
async fn requests_are_served_over_a_duplex_stream() -> Result<()> {
    let (client, server) = serve();
    let mut client = BufReader::new(client);

    let response = request(
        &mut client,
        json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize" }),
    )
    .await?;
    assert_eq!(response["id"], 1);
    assert_eq!(
        response["result"]["serverInfo"]["name"],
        "rust-analyzer-mcp"
    );

    // The notification draws no response, so the next line has to be the answer to the request
    // that follows it.
    send(
        &mut client,
        json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
    )
    .await?;
    let response = request(
        &mut client,
        json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
    )
    .await?;
    assert_eq!(response["id"], 2);
    assert!(
        response["result"]["tools"]
            .as_array()
            .is_some_and(|tools| !tools.is_empty()),
        "got: {response}"
    );

    // An EOF ends the server without an error and without any further output.
    client.shutdown().await?;
    let mut rest = String::new();
    timeout(TIMEOUT, client.read_to_string(&mut rest)).await??;
    assert_eq!(rest, "");
    timeout(TIMEOUT, server).await???;

    Ok(())
}

#[tokio::test]
async fn a_failed_write_is_reported() -> Result<()> {
    // The request stays readable after the client is gone, but its response has nowhere to go.
    let server = {
        let (mut client, server) = serve();
        client
            .write_all(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}\n")
            .await?;
        server
    };

    let error = timeout(TIMEOUT, server).await??.unwrap_err();
    let error = error.downcast::<std::io::Error>()?;
    assert_eq!(error.kind(), std::io::ErrorKind::BrokenPipe);

    Ok(())
}

/// A host that embeds the server must still react to these signals after it served a connection.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn signals_are_left_to_the_host() -> Result<()> {
    let (mut client, server) = serve();
    client.shutdown().await?;
    timeout(TIMEOUT, server).await???;

    let status = std::fs::read_to_string("/proc/self/status")?;
    let caught = status
        .lines()
        .find_map(|line| line.strip_prefix("SigCgt:"))
        .expect("the kernel reports the caught signals");
    let caught = u64::from_str_radix(caught.trim(), 16)?;
    for (name, number) in [("SIGHUP", 1), ("SIGINT", 2), ("SIGTERM", 15)] {
        assert_eq!(
            caught & (1 << (number - 1)),
            0,
            "the server left a handler for {name} behind"
        );
    }

    Ok(())
}

/// Starts a server on one end of an in-memory stream and returns the other end.
fn serve() -> (DuplexStream, JoinHandle<Result<()>>) {
    // Smaller than a `tools/list` response, which therefore takes many partial writes.
    let (client, stream) = tokio::io::duplex(64);
    let (reader, writer) = tokio::io::split(stream);
    let server = tokio::spawn(async move {
        RustAnalyzerMCPServer::new()
            .run_with_streams(reader, writer)
            .await
    });

    (client, server)
}

/// Sends `message` and returns the next line the server writes.
async fn request(client: &mut BufReader<DuplexStream>, message: Value) -> Result<Value> {
    send(client, message).await?;

    let mut response = String::new();
    timeout(TIMEOUT, client.read_line(&mut response)).await??;
    Ok(serde_json::from_str(&response)?)
}

async fn send(client: &mut BufReader<DuplexStream>, message: Value) -> Result<()> {
    timeout(TIMEOUT, client.write_all(format!("{message}\n").as_bytes())).await??;
    Ok(())
}
