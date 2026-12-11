# EdgeLink

One mouse and keyboard for your Mac and Windows PC. Move the pointer off the edge of your Mac's screen and keep working on your PC; copy on one, paste on the other.

**Website & downloads:** https://akashsinghtkd.github.io/edgelink/

## Features
- Seamless edge crossing with a drag-to-arrange screen layout
- Shared clipboard (text and images)
- Pair once with a 6-digit code; reconnects automatically
- End-to-end encrypted (X25519 + ChaCha20-Poly1305), local network only

## Build
```sh
cargo build --release                                   # macOS (host)
cargo build --release --target x86_64-pc-windows-gnu    # Windows (client)
./package-mac.sh --no-install                           # signed EdgeLink.app in dist/
```

The website lives in `website/` and is published with GitHub Pages.
