#!/usr/bin/env bash
# AM-CONTRACT DIST1: 原生构建成功后交付项目LICENSE和NOTICE，第三方许可证保持原样。验收LIC1
set -euo pipefail

task_project=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
task_profile=debug
task_profile_args=()
while (($#)); do
    case "$1" in
        --release) task_profile=release; task_profile_args=(--release) ;;
        -h|--help)
            printf '%s\n' '用法：tools/build-desktop.sh [--release]' \
                '原生编译图形程序，不使用 Docker。Linux 私有依赖可先运行 tools/prepare-desktop-runtime.sh 准备。'
            exit 0 ;;
        *) printf '未知参数：%s\n' "$1" >&2; exit 2 ;;
    esac
    shift
done

task_platform=$(uname -s | tr '[:upper:]' '[:lower:]')-$(uname -m)
task_output="$task_project/dist/native/$task_platform"
mkdir -p "$task_output"
task_target="$task_project/target/desktop-local"
task_runtime=${AUTO_MONITOR_DESKTOP_BUILD_RUNTIME:-$task_project/target/native-runtime}
if [[ $(uname -s) == Linux && -d "$task_runtime/lib/pkgconfig" ]]; then
    task_triple=$(rustc -vV | sed -n 's/^host: //p')
    if [[ "$task_triple" != x86_64-unknown-linux-gnu ]]; then
        printf '%s\n' '当前私有 Linux 运行库只支持 x86_64；其他平台请使用本机 GTK/WebKit 构建。' >&2
        exit 2
    fi
    task_linker="$task_project/target/native-tools/native-desktop-cc"
    mkdir -p "$(dirname "$task_linker")"
    cat > "$task_linker" <<'CC'
#!/bin/sh
set -eu
task_previous=
task_output=
for task_argument do
    if [ "$task_previous" = -o ]; then task_output="$task_argument"; break; fi
    task_previous=$task_argument
done
case "$task_output" in
    */x86_64-unknown-linux-gnu/*)
        task_sysroot="$AUTO_MONITOR_DESKTOP_BUILD_RUNTIME/x86_64-conda-linux-gnu/sysroot"
        exec cc --sysroot="$task_sysroot" -B"$task_sysroot/usr/lib64/" \
            -L"$task_sysroot/lib64" -L"$task_sysroot/usr/lib64" \
            -Wl,-rpath-link,"$AUTO_MONITOR_DESKTOP_BUILD_RUNTIME/lib" \
            -Wl,-rpath-link,"$task_sysroot/lib64" "$@" ;;
    *) exec cc "$@" ;;
esac
CC
    chmod +x "$task_linker"
    AUTO_MONITOR_DESKTOP_BUILD_RUNTIME="$task_runtime" \
        PKG_CONFIG_PATH="$task_runtime/lib/pkgconfig:$task_runtime/share/pkgconfig" \
        CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER="$task_linker" \
        CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=2 \
        python3 "$task_project/tools/cargo.py" build --locked --offline --manifest-path "$task_project/Cargo.toml" \
        --target-dir "$task_target" --target "$task_triple" -p auto-monitor-desktop \
        "${task_profile_args[@]}" 2>&1 | tee "$task_output/build.log"
    # Rust code changes do not require copying the same GUI runtime again.
    task_runtime_key=$({ sha256sum "$task_project/tools/package-desktop-runtime.py" "$task_project/tools/desktop-runtime.lock" "$task_project/crates/auto-monitor-desktop/launcher/linux.c"; printf '%s' "$task_runtime"; } | sha256sum | cut -d ' ' -f 1)
    task_previous_runtime=""
    if [[ ! -f "$task_output/runtime/.packaging-inputs" ]] || [[ $(cat "$task_output/runtime/.packaging-inputs") != "$task_runtime_key" ]]; then
    # Stage into a new directory so a packaging failure preserves the last good runtime.
    task_stage="$task_output/runtime-stage"
    if [[ -e "$task_stage" ]]; then
        printf '上次运行库暂存目录仍在，请先检查：%s\n' "$task_stage" >&2
        exit 2
    fi
    python3 "$task_project/tools/package-desktop-runtime.py" "$task_runtime" "$task_stage" \
        --launcher "$task_project/crates/auto-monitor-desktop/launcher/linux.c"
    # Runtime resources have absolute prefixes, so rewrite them for the final path.
    python3 - "$task_stage" "$task_output/runtime" "$task_project" <<'PY'
import importlib.util
import sys
from pathlib import Path
spec = importlib.util.spec_from_file_location('runtime_pack', Path(sys.argv[3]) / 'tools/package-desktop-runtime.py')
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)
old, new = sys.argv[1].encode(), sys.argv[2].encode()
for path in Path(sys.argv[1]).rglob('*'):
    if path.is_file() and not path.is_symlink():
        data = path.read_bytes()
        if old in data:
            path.write_bytes(module.binary_prefix(data, old, new) if data.startswith(b'\x7fELF') else data.replace(old, new))
PY
    task_previous_runtime=""
    if [[ -e "$task_output/runtime" ]]; then
        task_previous_runtime="$task_output/runtime-previous-$(date +%s)"
        mv "$task_output/runtime" "$task_previous_runtime"
    fi
    mv "$task_stage" "$task_output/runtime"
        printf '%s\n' "$task_runtime_key" > "$task_output/runtime/.packaging-inputs"
    fi
    mkdir -p "$task_output/libexec"
    # The private loader maps the core as a regular file. Truncating it with cp
    # can SIGBUS an existing window; publish a new inode through atomic rename.
    task_launcher_stage=$(mktemp "$task_output/.launcher-XXXXXX")
    trap 'rm -f -- "$task_launcher_stage"' EXIT
    cc -O2 -Wall -Wextra -Werror "$task_project/crates/auto-monitor-desktop/launcher/linux.c" -o "$task_launcher_stage"
    chmod 755 "$task_launcher_stage"
    python3 "$task_project/tools/publish-desktop-binary.py" "$task_target/$task_triple/$task_profile/auto-monitor-desktop" "$task_output/libexec/auto-monitor-desktop-core"
    python3 "$task_project/tools/publish-desktop-binary.py" "$task_launcher_stage" "$task_output/auto-monitor-desktop"
    rm -f -- "$task_launcher_stage"
    trap - EXIT
    printf 'environment=native-private-runtime\nhost_glibc=%s\nprofile=%s\n' "$(getconf GNU_LIBC_VERSION)" "$task_profile" > "$task_output/build-environment.txt"
    "$task_output/auto-monitor-desktop" --help
    if [[ -n "$task_previous_runtime" ]]; then rm -rf -- "$task_previous_runtime"; fi
else
    if [[ $(uname -s) == Linux ]] && ! pkg-config --exists 'glib-2.0 >= 2.70' gtk+-3.0 webkit2gtk-4.1; then
        printf '%s\n' '缺少 GTK/WebKit 本机开发文件。请先运行 tools/prepare-desktop-runtime.sh。' >&2
        exit 2
    fi
    CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0 \
        python3 "$task_project/tools/cargo.py" build --locked --manifest-path "$task_project/Cargo.toml" \
        --target-dir "$task_target" -p auto-monitor-desktop "${task_profile_args[@]}" \
        2>&1 | tee "$task_output/build.log"
    python3 "$task_project/tools/publish-desktop-binary.py" "$task_target/$task_profile/auto-monitor-desktop" "$task_output/auto-monitor-desktop"
    printf 'environment=native\nprofile=%s\n' "$task_profile" > "$task_output/build-environment.txt"
fi
chmod +x "$task_output/auto-monitor-desktop"
install -m 644 "$task_project/LICENSE" "$task_project/NOTICE" "$task_output/"
printf '图形程序已生成：%s\n' "$task_output/auto-monitor-desktop"
