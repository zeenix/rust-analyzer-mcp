mod integration {
    mod diagnostics;
    mod edits;
    mod fake_rust_analyzer;
    mod features;
    mod mcp_server_test;
    mod notifications;
    mod rename;
    mod set_workspace;
    mod shared_test;
    mod shutdown;
    mod symbols;
    mod symbols_while_loading;
}
mod unit {
    mod protocol {
        mod request_tests;
        mod tool_tests;
    }
}
