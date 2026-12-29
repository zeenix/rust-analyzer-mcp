//! A stand-in for rust-analyzer, for tests that need it to behave in a way they can rely on.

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

/// A shell script that takes rust-analyzer's place.
pub struct FakeRustAnalyzer {
    dir: TempDir,
}

impl FakeRustAnalyzer {
    /// Installs a script that runs `on_launch` once and `on_request` for every request.
    ///
    /// Both are shell code. `on_request` finds the request in `$message`. It must answer the
    /// request with `respond RESULT`, because the server waits for an answer to each of them. `send
    /// MESSAGE` sends any other message. `$0` is the path of the script, see [`Self::executable`].
    pub fn install(on_launch: &str, on_request: &str) -> Result<Self> {
        let fake = Self {
            dir: TempDir::new()?,
        };
        let script = SCRIPT
            .replace("@ON_LAUNCH@", on_launch)
            .replace("@ON_REQUEST@", on_request);
        fs::write(fake.executable(), script)?;
        fs::set_permissions(fake.executable(), fs::Permissions::from_mode(0o755))?;

        Ok(fake)
    }

    /// The path of the script.
    pub fn executable(&self) -> PathBuf {
        self.dir.path().join("rust-analyzer")
    }

    /// The response to a tool call, from a new server that uses this rust-analyzer.
    ///
    /// The server is started in `current_dir` without a workspace argument, and has exited by the
    /// time this returns.
    pub async fn call_tool(
        &self,
        current_dir: &Path,
        name: &str,
        arguments: Value,
    ) -> Result<Value> {
        let mut server = Command::new(env!("CARGO_BIN_EXE_rust-analyzer-mcp"))
            .current_dir(current_dir)
            .env("PATH", self.search_path()?)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()?;

        let request = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": { "name": name, "arguments": arguments }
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

    /// A `PATH` on which the server finds this executable before the real rust-analyzer.
    fn search_path(&self) -> Result<OsString> {
        let inherited = std::env::var_os("PATH").unwrap_or_default();
        let dirs =
            std::iter::once(self.dir.path().to_path_buf()).chain(std::env::split_paths(&inherited));

        Ok(std::env::join_paths(dirs)?)
    }
}

const SCRIPT: &str = r#"#!/bin/sh
send() {
    printf 'Content-Length: %d\r\n\r\n%s' "${#1}" "$1"
}

respond() {
    send "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":$1}"
}

@ON_LAUNCH@
while read -r _ length; do
    # The header ends in a carriage return and is followed by an empty line.
    length=${length%?}
    read -r _
    message=$(dd bs=1 count="$length" 2> /dev/null)
    # Only requests have an id. Notifications are not answered.
    id=$(printf '%s' "$message" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
    [ -n "$id" ] || continue
    @ON_REQUEST@
done
"#;

/// How long the server gets to respond and exit.
///
/// This is shorter than the 30 seconds that the server waits for a workspace to load, so a test
/// fails when the server waits for a load that never finishes.
const TIMEOUT: Duration = Duration::from_secs(20);
