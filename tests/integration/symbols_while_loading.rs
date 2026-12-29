//! Tests what the symbols tool answers while rust-analyzer is loading the workspace.
//!
//! Whether a request arrives while rust-analyzer still reads the workspace depends on timing, so a
//! script takes its place and controls the order of events.

use anyhow::{anyhow, Result};
use serde_json::{json, Value};
use std::path::Path;

use super::fake_rust_analyzer::FakeRustAnalyzer;

#[tokio::test]
async fn symbols_are_asked_for_until_the_file_is_known() -> Result<()> {
    let rust_analyzer = FakeRustAnalyzer::install("asked=0", LOADING_TWICE)?;
    let project = Path::new(env!("CARGO_MANIFEST_DIR")).join("test-project");

    let response = rust_analyzer
        .call_tool(
            &project,
            "rust_analyzer_symbols",
            json!({ "file_path": "src/lib.rs" }),
        )
        .await?;

    let text = response["result"]["content"][0]["text"]
        .as_str()
        .ok_or_else(|| anyhow!("no text in the response: {response}"))?;
    let symbols: Value = serde_json::from_str(text)?;
    assert_eq!(symbols, json!([{ "name": "found" }]));

    Ok(())
}

/// Answers two requests for symbols with `null`, one for each load of the workspace.
///
/// The first load finishes after the first answer. The second load starts while the second request
/// is in flight and never finishes, but the file is known by the time of the third request.
const LOADING_TWICE: &str = r#"
    report_quiescent() {
        status="{\"health\":\"ok\",\"quiescent\":$1}"
        method=experimental/serverStatus
        send "{\"jsonrpc\":\"2.0\",\"method\":\"$method\",\"params\":$status}"
    }

    case "$message" in
        *'"textDocument/documentSymbol"'*) asked=$((asked + 1)) ;;
        *) respond '{}'; continue ;;
    esac
    case $asked in
        1) respond null; report_quiescent true ;;
        2) report_quiescent false; respond null ;;
        *) respond '[{"name":"found"}]' ;;
    esac
"#;
