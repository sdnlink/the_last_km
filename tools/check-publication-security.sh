#!/bin/bash
set -euo pipefail

# AM-CONTRACT SEC-01: 扫描冻结候选相对本次基线的变更，固定规则并脱敏输出。
check_secrets() {
    printf '[extend]\nuseDefault = true\n' > "$scratch/rules.toml"
    : > "$scratch/empty-ignore"
    cd "$scratch"
    unset GITLEAKS_CONFIG GITLEAKS_CONFIG_TOML
    local base
    base=$(git -C "$candidate" rev-parse --verify --end-of-options "${AUTO_MONITOR_PUBLICATION_BASE:-HEAD^}^{commit}")
    # The input stream is the candidate diff. Scanner configuration and
    # inline exceptions cannot be supplied by the candidate workspace.
    git -C "$candidate" diff --no-ext-diff --no-textconv --no-color --text --unified=0 --output-indicator-new='>' "$base" HEAD -- |
        awk '/^>/ { print substr($0, 2) }' |
        gitleaks stdin --config "$scratch/rules.toml" --gitleaks-ignore-path "$scratch/empty-ignore" \
            --ignore-gitleaks-allow --redact=100 --no-banner --no-color
}

# AM-CONTRACT SEC-02: 用外部公告库审计候选 Cargo.lock，隔离项目和用户的审计配置。
check_rust_dependencies() {
    case "${AUTO_MONITOR_RUSTSEC_DB:-}" in
        /*) ;;
        *) printf '%s\n' '请将 AUTO_MONITOR_RUSTSEC_DB 配置为外部 RustSec 公告库的绝对路径' >&2; return 2 ;;
    esac
    if [ ! -f "$candidate/Cargo.lock" ] || [ -L "$candidate/Cargo.lock" ] ||
        [ ! -d "$AUTO_MONITOR_RUSTSEC_DB/crates" ]; then
        printf '%s\n' '缺少候选 Cargo.lock 或 RustSec crates 公告目录，或 Cargo.lock 为符号链接' >&2
        return 2
    fi
    local advisory
    advisory=$(find "$AUTO_MONITOR_RUSTSEC_DB/crates" -type f -name 'RUSTSEC-*.md' -print -quit)
    if [ -z "$advisory" ]; then
        printf '%s\n' 'RustSec 公告库为空' >&2
        return 2
    fi
    cd "$scratch"
    mkdir cargo-home
    CARGO_HOME="$scratch/cargo-home" cargo-audit audit --no-fetch --no-yanked \
        --db "$AUTO_MONITOR_RUSTSEC_DB" --file "$candidate/Cargo.lock"
}

case "${1:-}" in
    secret_scan|security_scan) ;;
    *) printf '%s\n' '用法：check-publication-security.sh secret_scan|security_scan' >&2; exit 2 ;;
esac

candidate=$(pwd -P)
scratch=$(mktemp -d "${AUTO_MONITOR_EXECUTION_ROOT:-${TMPDIR:-/tmp}}/am-publication-security.XXXXXXXX")
trap 'rm -rf -- "$scratch"' EXIT
case "$1" in
    secret_scan) check_secrets ;;
    security_scan) check_rust_dependencies ;;
esac
