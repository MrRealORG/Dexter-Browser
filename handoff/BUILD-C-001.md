# Dexter-C-001 · D07 builder evidence

Base Dexter-B-001-Core.zip, SHA-256 df80b15afbe3b8059855c59b2cf19d2ad7f1c818733d873b6f226f0da94c9aa4. Separate local source snapshot. See [previous delivery](BUILD-B-001.md). D07 is in review. Windows execution and independent acceptance are pending.

## Delivered

Native x64 GUI host under crates/dexter-window. The renderer is unchanged. The native host opens the embedded article or one named file. Open, Reload, Sample and Info commands, Ctrl+O, F5, F12, arrows, Space, page keys, Home, End, wheel input, DPI resize, minimize/restore and close all use the single document viewport. A blocking message loop avoids idle polling. One reusable BGRA staging buffer is kept alongside the engine frame and is dropped on minimize. A failed file read keeps the previous document. An oversized surface shows a message instead of retrying in a loop. Rendering and file parsing are synchronous on the UI thread, so very large inputs can stall it.

## Reproduce

From the workspace root with stable Rust and the platform linker installed, run the following. A native Windows build needs a Windows linker and SDK. No dependency downloads are necessary with the bundled Cargo configuration and vendor directory.

    cargo fmt --all -- --check
    cargo clippy --workspace --all-targets --locked --offline -- -D warnings
    cargo test --workspace --release --offline --locked
    cargo build --profile desktop --locked --offline -p dexter-window

On Windows launch target/desktop/dexter-window.exe. On Linux the native build runs only the host rehearsal. To reproduce the cross-build with the x86_64-pc-windows-gnu Rust standard library and MinGW-w64 linker installed, run these additional commands.

    cargo clippy --target x86_64-pc-windows-gnu --workspace --all-targets --locked --offline -- -D warnings
    cargo build --profile desktop --target x86_64-pc-windows-gnu --locked --offline -p dexter-window
    cargo test --target x86_64-pc-windows-gnu --locked --offline --release -p dexter-window --no-run

The desktop profile inherits release and uses thin LTO, one code generation unit and symbol stripping. The packaged binary is target/x86_64-pc-windows-gnu/desktop/dexter-window.exe renamed Dexter.exe. The test launcher in tools goes beside that renamed file.

## Evidence and limitations

Linux x86-64, rustc 1.100.1. Formatting and strict Clippy passed for the host workspace, including Clippy on the Windows target. Release tests on Linux passed 231/231, including three new host tests. The portable rehearsal passed. Windows GUI and Windows host test executables linked. PE inspection confirmed x86-64 GUI and system DLL imports. The unsigned GUI file is 756736 bytes. SHA-256 c0f2b2d4e30ccf391ca541a9e033cb4a6fd93a1ca757fecaed5d949a3304632a identifies this build only. See [log](evidence/C-001.log).

No successful Windows or Wine execution. The Linux environment lacked a working graphical display. The native self-test, DPI scaling, dialog, idle CPU, target-PC responsiveness and native close behavior remain unverified. Do not infer a Windows pass from cross-compilation. Run the [Windows checklist](WINDOWS.md) before accepting D07. Keep WPT and D08 performance work separate.

## Dependency and native boundary

The engine keeps its unsafe-code prohibition and has no external crates. Only the Windows adapter uses windows-sys 0.61.2 with windows-link 0.2.1, both from Microsoft under MIT OR Apache-2.0. Source and license files are vendored. The portable executable package carries the MIT notices. These bindings use Windows system libraries without a separate runtime or embedded browser. The alternative of manual ABI definitions would add maintenance risk. Native calls are isolated in native.rs. Rust owns the frame, file-dialog buffer and thread-local state. GDI reads the top-down staging bytes during the call. The host does not store borrowed Rust pointers in native window data.

No sandbox, scripts, networking or production font support. Only open trusted fixtures. No source was published.
