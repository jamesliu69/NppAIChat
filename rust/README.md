# NppAIChatRust

Rust version of the NppAIChat plugin for Notepad++ (x64). Install instructions
and differences from the C++ version are in the [root README](../README.md#rust-version).

The dialog layouts and resources come from `../src/AIChat.rc`, compiled with
`NPPAICHAT_RUST` defined.

## Build

Needs the `x86_64-pc-windows-gnu` Rust toolchain and MinGW `windres` on `PATH`
(or set `WINDRES` to its full path). Run from the repository root:

```
cargo build --release --manifest-path rust/Cargo.toml
```

## Test

Unit tests:

```
cargo test --manifest-path rust/Cargo.toml
```

End-to-end test against a real Notepad++:

```
py rust/tests/qa_npp.py
```

It needs:

- a release build of the Rust DLL, and the C++ DLL at `build/verify/NppAIChat.dll`;
- Notepad++ installed in `C:\Program Files\Notepad++` (a portable copy is made in
  `build/qa-rust`; your own Notepad++ settings are not used);
- port 80 free on localhost.

The test opens Notepad++ windows and uses the clipboard. Only clipboard text is
restored afterwards, so save any copied image or file first.
