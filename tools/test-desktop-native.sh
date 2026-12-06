#!/usr/bin/env bash
set -euo pipefail
task_project=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
task_runtime=${AUTO_MONITOR_DESKTOP_BUILD_RUNTIME:-$task_project/target/native-runtime}
if [[ $(uname -s) != Linux || ! -d "$task_runtime/lib/pkgconfig" ]]; then
    exec python3 "$task_project/tools/cargo.py" test --locked --offline --manifest-path "$task_project/Cargo.toml" --target-dir "$task_project/target/desktop-local" -p auto-monitor-desktop --test task_log_session
fi
"$task_project/tools/build-desktop.sh"
task_output=$(mktemp /tmp/auto-monitor-desktop-test-build-XXXXXX)
trap 'rm -f -- "$task_output"' EXIT
AUTO_MONITOR_DESKTOP_BUILD_RUNTIME="$task_runtime" \
PKG_CONFIG_PATH="$task_runtime/lib/pkgconfig:$task_runtime/share/pkgconfig" \
CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER="$task_project/target/native-tools/native-desktop-cc" \
CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=2 \
python3 "$task_project/tools/cargo.py" test --locked --offline --manifest-path "$task_project/Cargo.toml" \
    --target-dir "$task_project/target/desktop-local" --target x86_64-unknown-linux-gnu \
    -p auto-monitor-desktop --test task_log_session --no-run --message-format=json > "$task_output"
task_test=$(python3 - "$task_output" <<'PY'
import json,sys
for line in open(sys.argv[1]):
    value=json.loads(line)
    if value.get('executable') and value.get('target',{}).get('name')=='task_log_session':
        print(value['executable'])
PY
)
case "$task_test" in
    "$task_project/target/desktop-local/"*) ;;
    *) printf '%s\n' '桌面测试程序不在本项目构建目录中' >&2; exit 2 ;;
esac
command -v patchelf >/dev/null || { printf '%s\n' '运行私有 glibc 测试程序需要构建工具 patchelf' >&2; exit 2; }
# Only the generated test binary is patched. Its native child fixtures use
# current_exe(), so they must also enter through the private ELF interpreter.
patchelf --set-interpreter "$task_runtime/x86_64-conda-linux-gnu/sysroot/lib64/ld-linux-x86-64.so.2" \
    --set-rpath "$task_runtime/lib:$task_runtime/x86_64-conda-linux-gnu/sysroot/lib64:$task_runtime/x86_64-conda-linux-gnu/sysroot/usr/lib64" "$task_test"
"$task_test"
