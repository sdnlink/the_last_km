#!/usr/bin/env bash
set -euo pipefail
task_project=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
if [[ $(uname -s) != Linux || $(uname -m) != x86_64 ]]; then
    printf '%s\n' '当前便携运行库只适用于 Linux x86_64；其他平台使用原生桌面构建。' >&2
    exit 2
fi
"$task_project/tools/build-desktop.sh" "$@"
task_git=${AUTO_MONITOR_BUILD_GIT:-$(command -v git)}
task_git_glibc=$(readelf --version-info "$task_git" | sed -n 's/.*Name: GLIBC_\([0-9.]*\).*/\1/p' | sort -Vu | tail -n 1)
if [[ -n "$task_git_glibc" && $(printf '%s\n' "$task_git_glibc" 2.28 | sort -V | tail -n 1) != 2.28 ]]; then
    printf '私有 Git 要求 glibc %s，请用 AUTO_MONITOR_BUILD_GIT 指定兼容 2.28 的原生 Git。\n' "$task_git_glibc" >&2
    exit 2
fi
task_distribution="$task_project/dist/native/linux-x86_64"
task_git_stage=$(mktemp "$task_distribution/libexec/.git-XXXXXX")
trap 'rm -f -- "$task_git_stage"' EXIT
cp -- "$task_git" "$task_git_stage"
chmod 755 "$task_git_stage"
strip --strip-debug "$task_git_stage"
python3 "$task_project/tools/publish-desktop-binary.py" "$task_git_stage" "$task_distribution/libexec/git"
ln -sfn git "$task_distribution/libexec/git-upload-pack"
git_license=${AUTO_MONITOR_BUILD_GIT_LICENSE:-/usr/share/common-licenses/GPL-2}
install -m 644 "$git_license" "$task_distribution/libexec/git-LICENSE.txt"
if [[ ! -x "$task_distribution/runtime/bin/bwrap" ]] && task_bwrap=$(command -v bwrap); then
    install -D -m 755 "$task_bwrap" "$task_distribution/runtime/bin/bwrap"
fi
CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0 python3 "$task_project/tools/cargo.py" build --locked --offline \
    --manifest-path "$task_project/Cargo.toml" --target-dir "$task_project/target/bootstrap-native" \
    -p auto-monitor-bootstrap
# This entry point must run before the private libc is loaded.
task_versions=$(readelf --version-info "$task_project/target/bootstrap-native/debug/auto-monitor-bootstrap" | sed -n 's/.*Name: GLIBC_\([0-9.]*\).*/\1/p' | sort -Vu)
task_highest=$(printf '%s\n' "$task_versions" | tail -n 1)
if [[ $(printf '%s\n' "$task_highest" 2.28 | sort -V | tail -n 1) != 2.28 ]]; then
    printf '便携入口要求 glibc %s，超过 2.28 基线；请使用兼容基线的本机工具链编译。\n' "$task_highest" >&2
    exit 2
fi
python3 "$task_project/tools/build-desktop-bundle.py" \
    "$task_project/dist/native/linux-x86_64" \
    "$task_project/target/bootstrap-native/debug/auto-monitor-bootstrap" \
    "$task_project/dist/native/linux-x86_64/AutoMonitor-x86_64.run"
