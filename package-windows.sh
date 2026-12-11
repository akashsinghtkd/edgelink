#!/bin/zsh
# Build edgelink.exe for Windows and wrap it in the per-user installer dist/EdgeLink-Setup.exe.
# Needs: rustup target x86_64-pc-windows-gnu, mingw-w64 (brew install mingw-w64), makensis (brew install makensis).
set -e
cd "$(dirname "$0")"
export PATH=/opt/homebrew/opt/rustup/bin:$HOME/.cargo/bin:$PATH
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
cargo build --release --target x86_64-pc-windows-gnu
mkdir -p dist
cp target/x86_64-pc-windows-gnu/release/edgelink.exe dist/edgelink.exe
# makensis crashes unless it runs with a UTF-8 locale.
(cd packaging/windows && LC_ALL=en_US.UTF-8 LANG=en_US.UTF-8 makensis -V2 \
  -DVERSION="$VERSION" -DEXE="$PWD/../../dist/edgelink.exe" -DOUT="$PWD/../../dist/EdgeLink-Setup.exe" installer.nsi)
echo "Built dist/EdgeLink-Setup.exe ($VERSION)"
shasum -a 256 dist/EdgeLink-Setup.exe dist/edgelink.exe | awk '{print toupper($1) "  " $2}'
