//! Tests for which workspaces rust-analyzer is launched on.
//!
//! These drive the server binary directly instead of going through the shared test daemon, whose
//! rust-analyzer is already running by the time a test gets to talk to it.

use anyhow::Result;
use serde_json::json;
use std::{fs, path::PathBuf};
use tempfile::TempDir;

use super::fake_rust_analyzer::FakeRustAnalyzer;

#[tokio::test]
async fn first_call_launches_rust_analyzer_only_on_the_new_workspace() -> Result<()> {
    // The server launches rust-analyzer in the root of its workspace, so the working directory
    // tells which workspace a launch is for. It is recorded before `initialize` is answered. The
    // server waits for that answer, so every launch is on record once the server has exited.
    let rust_analyzer = FakeRustAnalyzer::install(r#"pwd -P >> "$0.roots""#, "respond '{}'")?;
    let default_root = TempDir::new()?;
    let workspace = TempDir::new()?;

    let response = rust_analyzer
        .call_tool(
            default_root.path(),
            "rust_analyzer_set_workspace",
            json!({ "workspace_path": workspace.path() }),
        )
        .await?;

    assert!(
        response.get("result").is_some(),
        "the workspace was not set: {response}"
    );
    let roots = fs::read_to_string(rust_analyzer.executable().with_extension("roots"))?;
    let roots: Vec<_> = roots.lines().map(PathBuf::from).collect();
    assert_eq!(
        roots,
        [workspace.path().canonicalize()?],
        "rust-analyzer must only be launched on the workspace it was given, not on {}",
        default_root.path().display()
    );

    Ok(())
}
