#!/bin/zsh
# Build the Microsoft Store package (MSIX) for Windows.
#
#   ./package-msix.sh            test package, signed with a local test certificate
#                                (dist/EdgeLink-test.msix + dist/EdgeLink-test.cer)
#   ./package-msix.sh --store    unsigned package for Partner Center (dist/EdgeLink.msix);
#                                the Store signs it. Needs the app identity from
#                                Partner Center › Product identity, in packaging/msix/identity.env:
#                                  MSIX_NAME=12345Example.EdgeLink
#                                  MSIX_PUBLISHER=CN=XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX
#                                  MSIX_PUBLISHER_DISPLAY=Your Name
set -e
cd "$(dirname "$0")"
export PATH=/opt/homebrew/opt/rustup/bin:$HOME/.cargo/bin:/opt/homebrew/bin:$PATH

MODE=test
[[ "$1" == "--store" ]] && MODE=store

VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1).0
if [[ $MODE == store ]]; then
  [[ -f packaging/msix/identity.env ]] || { echo "packaging/msix/identity.env is missing (see the top of this script)" >&2; exit 1; }
  # Read KEY=value lines as plain text (names may contain &, spaces or quotes).
  while IFS='=' read -r key value; do
    case $key in
      MSIX_NAME) MSIX_NAME=$value ;;
      MSIX_PUBLISHER) MSIX_PUBLISHER=$value ;;
      MSIX_PUBLISHER_DISPLAY) MSIX_PUBLISHER_DISPLAY=$value ;;
    esac
  done < packaging/msix/identity.env
  [[ -n $MSIX_NAME && $MSIX_PUBLISHER == CN=* && -n $MSIX_PUBLISHER_DISPLAY ]] ||
    { echo "identity.env needs MSIX_NAME, MSIX_PUBLISHER (CN=...) and MSIX_PUBLISHER_DISPLAY" >&2; exit 1; }
  OUT=dist/EdgeLink.msix
else
  # Test identity. Windows only installs it after trusting dist/EdgeLink-test.cer.
  MSIX_NAME=EdgeLink.Test
  MSIX_PUBLISHER="CN=EdgeLink Test"
  MSIX_PUBLISHER_DISPLAY="EdgeLink (test)"
  OUT=dist/EdgeLink-test.msix
fi

cargo build --release --target x86_64-pc-windows-gnu
python3 packaging/msix/make_assets.py >/dev/null

STAGE=target/msix
rm -rf $STAGE; mkdir -p $STAGE/Assets dist
cp target/x86_64-pc-windows-gnu/release/edgelink.exe $STAGE/
cp packaging/msix/Assets/*.png $STAGE/Assets/
# XML-escape a value, then escape it for use as a sed replacement.
esc() { print -r -- "$1" | sed -e 's/&/\&amp;/g' -e 's/"/\&quot;/g' -e 's/</\&lt;/g' -e 's/>/\&gt;/g' | sed -e 's/[\\&|]/\\&/g'; }
sed -e "s|@NAME@|$(esc "$MSIX_NAME")|" -e "s|@PUBLISHER@|$(esc "$MSIX_PUBLISHER")|" \
    -e "s|@PUBLISHER_DISPLAY@|$(esc "$MSIX_PUBLISHER_DISPLAY")|" -e "s|@VERSION@|$VERSION|" \
    packaging/msix/AppxManifest.xml.in > $STAGE/AppxManifest.xml
python3 -c "import xml.dom.minidom,sys; xml.dom.minidom.parse(sys.argv[1])" $STAGE/AppxManifest.xml

rm -f $OUT
python3 packaging/msix/pack_msix.py $OUT $STAGE

if [[ $MODE == test ]]; then
  # A throwaway code-signing certificate whose subject matches the Publisher above.
  KEYS=target/msix-cert; mkdir -p $KEYS
  if [[ ! -f $KEYS/test.pfx ]]; then
    openssl req -x509 -newkey rsa:2048 -nodes -days 3650 -subj "/CN=EdgeLink Test" \
      -addext "extendedKeyUsage=codeSigning" -addext "basicConstraints=critical,CA:FALSE" \
      -keyout $KEYS/test.key -out $KEYS/test.pem 2>/dev/null
    openssl pkcs12 -export -inkey $KEYS/test.key -in $KEYS/test.pem -out $KEYS/test.pfx -passout pass:edgelink
  fi
  openssl x509 -in $KEYS/test.pem -outform der -out dist/EdgeLink-test.cer
  osslsigncode sign -pkcs12 $KEYS/test.pfx -pass edgelink -h sha256 -in $OUT -out $OUT.signed >/dev/null
  mv $OUT.signed $OUT
  osslsigncode verify -CAfile $KEYS/test.pem -in $OUT 2>&1 | grep -E "Signature verification|Message digest" || true
fi
echo "Built $OUT ($VERSION, $MSIX_NAME)"
echo "SHA256 $(shasum -a 256 $OUT | cut -d" " -f1 | tr a-f A-F)"
