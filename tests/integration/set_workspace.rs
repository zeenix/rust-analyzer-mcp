//! Tests for which workspaces rust-analyzer is launched on.
//!
//! These drive the server binary directly instead of going through the shared test daemon, whose
//! rust-analyzer is already running by the time a test gets to talk to it.

use anyhow::{anyhow, ensure, Result};
use serde_json::{json, Value};
use std::{
    ffi::OsString,
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tempfile::TempDir;
use tokio::{io::AsyncWriteExt, process::Command};

#[tokio::test]
async fn first_call_launches_rust_analyzer_only_on_the_new_workspace() -> Result<()> {
    let rust_analyzer = FakeRustAnalyzer::install()?;
    let default_root = TempDir::new()?;
    let workspace = TempDir::new()?;

    let response = set_workspace(&rust_analyzer, default_root.path(), workspace.path()).await?;

    assert!(
        response.get("result").is_some(),
        "the workspace was not set: {response}"
    );
    assert_eq!(
        rust_analyzer.launch_roots()?,
        [workspace.path().canonicalize()?],
        "rust-analyzer must only be launched on the workspace it was given, not on {}",
        default_root.path().display()
    );

    Ok(())
}

/// The response to `rust_analyzer_set_workspace` as the first tool call of a server that was
/// started in `current_dir` without a workspace argument.
async fn set_workspace(
    rust_analyzer: &FakeRustAnalyzer,
    current_dir: &Path,
    workspace: &Path,
) -> Result<Value> {
    let mut server = Command::new(env!("CARGO_BIN_EXE_rust-analyzer-mcp"))
        .current_dir(current_dir)
        .env("PATH", rust_analyzer.search_path()?)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()?;

    let request = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {
            "name": "rust_analyzer_set_workspace",
            "arguments": { "workspace_path": workspace }
        }
    });
    {
        // The server exits once its stdin is closed and the request is answered.
        let mut stdin = server.stdin.take().expect("stdin was piped");
        stdin.write_all(format!("{request}\n").as_bytes()).await?;
    }

    let output = tokio::time::timeout(TIMEOUT, server.wait_with_output())
        .await
        .map_err(|_| anyhow!("the server did not exit within {TIMEOUT:?}"))??;
    ensure!(
        output.status.success(),
        "the server failed: {}",
        output.status
    );

    Ok(serde_json::from_slice(&output.stdout)?)
}

/// An executable that takes rust-analyzer's place and records the directories it is launched in.
struct FakeRustAnalyzer {
    dir: TempDir,
}

impl FakeRustAnalyzer {
    fn install() -> Result<Self> {
        let dir = TempDir::new()?;
        let executable = dir.path().join("rust-analyzer");
        fs::write(&executable, FAKE_RUST_ANALYZER)?;
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o755))?;

        Ok(Self { dir })
    }

    /// A `PATH` on which the server finds this executable before the real rust-analyzer.
    fn search_path(&self) -> Result<OsString> {
        let inherited = std::env::var_os("PATH").unwrap_or_default();
        let dirs =
            std::iter::once(self.dir.path().to_path_buf()).chain(std::env::split_paths(&inherited));

        Ok(std::env::join_paths(dirs)?)
    }

    /// The directories this executable was launched in, in order.
    fn launch_roots(&self) -> Result<Vec<PathBuf>> {
        let roots = fs::read_to_string(self.dir.path().join("rust-analyzer.roots"))?;

        Ok(roots.lines().map(PathBuf::from).collect())
    }
}

/// The server launches rust-analyzer in the root of its workspace, so the working directory tells
/// which workspace a launch is for.
///
/// The directory is recorded before `initialize` is answered. The server waits for that answer, so
/// every launch is on record by the time the server responds to the tool call.
///
/// Every request gets an empty result, because the server waits for an answer to each of them.
const FAKE_RUST_ANALYZER: &str = r#"#!/bin/sh
pwd -P >> "$0.roots"
while read -r _ length; do
    # The header ends in a carriage return and is followed by an empty line.
    length=${length%?}
    read -r _
    # Only requests have an id. Notifications are not answered.
    id=$(dd bs=1 count="$length" 2> /dev/null | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
    if [ -n "$id" ]; then
        response="{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{}}"
        printf 'Content-Length: %d\r\n\r\n%s' "${#response}" "$response"
    fi
done
"#;

/// How long the server gets to respond and exit. This only matters if it hangs.
const TIMEOUT: Duration = Duration::from_secs(30);
