#!/usr/bin/env bash
set -euo pipefail

task_project=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
task_tools="$task_project/target/native-tools"
mkdir -p "$task_tools"
if [[ ! -x "$task_tools/bin/micromamba" ]]; then
    curl --fail --location --connect-timeout 15 --retry 2 \
        https://conda.anaconda.org/conda-forge/linux-64/micromamba-2.10.0-0.tar.bz2 \
        --output "$task_tools/micromamba.tar.bz2"
    printf '%s  %s\n' 9a97976244929bbae28fb1fae504e74a3e7e6d1932870e3a03321f01b7fbd07b "$task_tools/micromamba.tar.bz2" | sha256sum --check
    tar -xjf "$task_tools/micromamba.tar.bz2" -C "$task_tools" bin/micromamba
fi
# The pinned sysroot supplies the private 2.34 loader/libc. This override selects
# packages for that supplied runtime; it does not alter the host libc.
CONDA_OVERRIDE_GLIBC=2.34 "$task_tools/bin/micromamba" --no-rc \
    --root-prefix "$task_tools/mamba-root" create \
    --prefix "$task_project/target/native-runtime" --yes \
    --file "$task_project/tools/desktop-runtime.lock"
