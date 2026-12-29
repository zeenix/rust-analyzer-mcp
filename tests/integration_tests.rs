mod integration {
    mod diagnostics;
    mod edits;
    mod features;
    mod mcp_server_test;
    mod notifications;
    mod rename;
    mod set_workspace;
    mod shared_test;
    mod shutdown;
    mod symbols;
}
mod unit {
    mod protocol {
        mod request_tests;
        mod tool_tests;
    }
}
