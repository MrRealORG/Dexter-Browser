# Dexter-D-001 · Experimental reader

Built from the complete Dexter-C-001-Source.zip (c9b80c3212b7dd9894b546947fe2c39027d5fc353ac576ad082f1a1841e3af0c). The owner confirmed C-001 running on Windows. These results describe the separate D-001 snapshot, which needs its own Windows review. [Prior build](BUILD-C-001.md) · [Security scope](../security/README.md).

## Changes

- System outline fonts through the optional FontMetrics and Raster interfaces. The engine's deterministic bitmap path remains available. The host loads local Times New Roman, Arial and Consolas regular/bold on Windows or DejaVu on Linux. Generic families and a small alias list participate in the cascade. No system font files are redistributed. The cache resets at 4,096 masks or 2 MiB of coverage data, excluding map overhead and font files. Glyphs over 256 CSS pixels fall back. This first pass supports proportional advances and grayscale antialiasing, without complex-script shaping, full kerning, bidi or comprehensive font fallback.
- Win32 address edit control, Ctrl+L, Go, Back, text link hit testing, F5 reload and background network work. The child uses the same executable with a private pipe protocol. Delivery failures leave the existing page available. The host parses the simplified result on the UI thread.
- Reader scope is deliberate. HTTPS HTML with text and basic structure only. Treat inputs as UTF-8, remove active content and external references except user-followed links, retain alternative image text and apply the reader stylesheet. Links use the final response URL. Fragment navigation, base elements, external assets, authentication and dynamic sites are unsupported. Large files and script shells may be refused. This is not a production sandbox.
- Added host dependencies ab_glyph, url, ureq and rustls with ring and public roots. The host includes native cryptographic routines from ring. Rustls marks this provider deprecated for lack of post-quantum groups. Certificate and hostname validation remain on. No custom cryptography. The independent engine still uses only the Rust standard library. Keep the locked, vendored dependencies, their licenses and .cargo/config.toml together.

## Reproduction and results

Linux x86-64, rustc 1.100.1. Stable Rust, a linker and a C compiler for ring are required. Run at the project root. The last two commands require the Windows GNU standard library and MinGW-w64 cross tools. On native Windows, omit the target flag and use the installed Windows linker.

    cargo fmt --all -- --check
    cargo clippy --workspace --all-targets --offline --locked -- -D warnings
    cargo test --workspace --release --offline --locked
    python3 tools/test_https.py
    cargo clippy --workspace --all-targets --offline --locked --target x86_64-pc-windows-gnu -- -D warnings
    cargo build --offline --locked --profile desktop -p dexter-window --target x86_64-pc-windows-gnu

236 default release tests passed. The one opt-in HTTPS test ran separately and passed. It uses Python, OpenSSL, a temporary CA and a loopback server. Its replacement resolver and root only exist in tests. An untrusted certificate was rejected. The test then checked trusted HTTPS, gzip decoding, relative redirect, redirect loops, downgrade, non-HTML and response size. Other tests exercise URL boundaries, reader conversion and link hit testing, font coverage, CSS inheritance and 88 exact scroll comparisons. Both Clippy runs passed. See [log](evidence/D-001.log).

The cross-built GUI executable is 3,245,568 bytes with SHA-256 1d2b28d7ba94ff3673871fde4e48460f511f3eb3aed243238b18f0cbf6a8d547. No successful public-site run is claimed. The Linux helper could not resolve example.com in this environment. No Windows display, target PC, physical input, public HTTPS compatibility, full process sandbox or performance claim is verified. Next run Check-Dexter.cmd and [the review steps](../START-HERE.md) on Windows.
