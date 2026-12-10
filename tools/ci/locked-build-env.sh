# shellcheck shell=bash
# Source before invoking NSH: it honors CARGO for generated builds. Cargo itself
# resets CARGO inside `cargo run`, so NSH's xtask also adds --locked explicitly.
# Pin nested commands that change directory into the sibling NSH workspace.
# macOS defaults to zsh, where BASH_SOURCE is unset. Keep the zsh prompt
# expansion inside eval so bash and ShellCheck do not try to parse it directly.
if [ -n "${ZSH_VERSION:-}" ]; then
  # shellcheck disable=SC2016
  _iptv_env_script=$(eval 'printf "%s" "${(%):-%x}"')
elif [ -n "${BASH_SOURCE[0]:-}" ]; then
  _iptv_env_script="${BASH_SOURCE[0]}"
else
  _iptv_env_script="$0"
fi
_iptv_env_dir=$(cd "$(dirname "$_iptv_env_script")" && pwd)
unset _iptv_env_script

RUSTUP_TOOLCHAIN=$(python3 -c 'import sys,tomllib; print(tomllib.load(open(sys.argv[1], "rb"))["toolchain"]["channel"])' "$_iptv_env_dir/../../rust-toolchain.toml")
export RUSTUP_TOOLCHAIN
if command -v rustup >/dev/null 2>&1; then
  IPTV_REAL_CARGO=$(rustup which --toolchain "$RUSTUP_TOOLCHAIN" cargo)
else
  # A distribution or Nix toolchain has no rustup to select the pinned release.
  # Use the Cargo on PATH; the workspace rust-version rejects an older one.
  IPTV_REAL_CARGO=$(command -v cargo) || {
    echo "locked-build-env.sh: neither rustup nor cargo is on PATH" >&2
    # shellcheck disable=SC2317
    return 1 2>/dev/null || exit 1
  }
  echo "locked-build-env.sh: rustup not found; using $IPTV_REAL_CARGO ($("$IPTV_REAL_CARGO" --version 2>/dev/null)) instead of pinned Rust $RUSTUP_TOOLCHAIN" >&2
fi
export IPTV_REAL_CARGO
CARGO_PATH="$_iptv_env_dir/locked-cargo.py"
unset _iptv_env_dir
export CARGO="$CARGO_PATH"
