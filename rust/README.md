# Rust port (in progress)

This directory currently contains only request JSON and SSE data parsing. It is
not a Notepad++ plugin and cannot replace the existing C++ DLL yet.

Run the core tests with `cargo test`. The remaining work includes the plugin
ABI, dockable UI, configuration, HTTP streaming, images, and integration tests
against Notepad++.
