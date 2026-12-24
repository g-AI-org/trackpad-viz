#!/bin/sh
# Cross-build trackpad-viz on macOS (M5) for mbp-i5 (x86_64-unknown-linux-gnu)
# against a temporary sysroot copied read-only from mbp-i5.
set -eu

project_dir=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
target="${MBP_TARGET:-felg@10.0.0.152}"
identity="${MBP_IDENTITY:-$HOME/.ssh/sbm_remote_ed25519}"
build_dir="$project_dir/build"
work_dir=$(mktemp -d "${TMPDIR:-/tmp}/mbp-trackpad-viz.XXXXXX")
sysroot="$work_dir/sysroot"
linker="$work_dir/zig-cc-x86_64-linux-gnu.sh"

trap 'rm -rf "$work_dir"' EXIT HUP INT TERM
mkdir -p "$sysroot" "$build_dir"

remote() {
    ssh -o BatchMode=yes -o IdentitiesOnly=yes -o ConnectTimeout=8 -i "$identity" "$target" "$@"
}

printf 'Fetching target Wayland/EGL libraries and pkg-config metadata from %s...\n' "$target"
remote 'tar -chf - -C / \
    usr/lib/libwayland-client.so \
    usr/lib/libwayland-client.so.0 \
    usr/lib/libwayland-egl.so \
    usr/lib/libwayland-egl.so.1 \
    usr/lib/libEGL.so \
    usr/lib/libEGL.so.1 \
    usr/lib/libGLESv2.so \
    usr/lib/libGLESv2.so.2 \
    usr/lib/libffi.so \
    usr/lib/libffi.so.8 \
    usr/lib/libGLdispatch.so \
    usr/lib/libGLdispatch.so.0 \
    usr/lib/pkgconfig/wayland-client.pc \
    usr/lib/pkgconfig/wayland-egl.pc \
    usr/lib/pkgconfig/egl.pc \
    usr/lib/pkgconfig/glesv2.pc \
    usr/lib/pkgconfig/libffi.pc' | tar -xf - -C "$sysroot"

cat > "$linker" << EOF
#!/bin/sh
exec zig cc -target x86_64-linux-gnu.2.38 -L"$sysroot/usr/lib" "\$@"
EOF
chmod +x "$linker"

printf 'Cross-building x86_64-unknown-linux-gnu release binary...\n'
(
    cd "$project_dir"
    PKG_CONFIG_ALLOW_CROSS=1 \
    PKG_CONFIG_SYSROOT_DIR="$sysroot" \
    PKG_CONFIG_PATH="$sysroot/usr/lib/pkgconfig" \
    CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER="$linker" \
    cargo build --release --target x86_64-unknown-linux-gnu
)

bin="$build_dir/trackpad-viz"
cp "$project_dir/target/x86_64-unknown-linux-gnu/release/trackpad-viz" "$bin"
file "$bin"
shasum -a 256 "$bin"
