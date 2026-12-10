#!/usr/bin/env bash
# Copies a matching native runner and NSH assets from one APK into Gradle.
# Usage: tools/sync-host.sh [--release] [--no-build] [--tsx]
# --tsx: package App.tsx with the app's Rust components. The default is the Rust root.
# --release: arm64-v8a and armeabi-v7a (ABIS=... to choose), smallest libraries.
# ABIS also limits development builds (default x86_64,arm64-v8a).
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
app="$root/crates/iptv-app"
nsh=${NSH:-$root/../nsh-patina/target/release/nsh}
out="$root/hosts/android/app/build/nsh"
entry=.
mode=rust
release=false
no_build=false
for option in "$@"; do
  case "$option" in
    --release) release=true ;;
    --no-build) no_build=true ;;
    --tsx) entry=App.tsx; mode=tsx ;;
    *) echo "Usage: tools/sync-host.sh [--release] [--no-build] [--tsx]" >&2; exit 2 ;;
  esac
done

abis=${ABIS:-x86_64,arm64-v8a}
if $release; then
  abis=${ABIS:-arm64-v8a,armeabi-v7a}
  export CARGO_PROFILE_RELEASE_LTO=fat CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1
  export CARGO_PROFILE_RELEASE_OPT_LEVEL=s
  export CARGO_PROFILE_RUNNER_LTO=fat CARGO_PROFILE_RUNNER_CODEGEN_UNITS=1
  export CARGO_PROFILE_RUNNER_OPT_LEVEL=s
fi
export CARGO_PROFILE_RELEASE_LTO=${CARGO_PROFILE_RELEASE_LTO:-thin}
export CARGO_PROFILE_RELEASE_CODEGEN_UNITS=${CARGO_PROFILE_RELEASE_CODEGEN_UNITS:-16}
export CARGO_PROFILE_RUNNER_LTO=${CARGO_PROFILE_RUNNER_LTO:-$CARGO_PROFILE_RELEASE_LTO}
export CARGO_PROFILE_RUNNER_CODEGEN_UNITS=${CARGO_PROFILE_RUNNER_CODEGEN_UNITS:-$CARGO_PROFILE_RELEASE_CODEGEN_UNITS}

IFS=, read -ra target_abis <<< "$abis"
for abi in "${target_abis[@]}"; do
  case "$abi" in
    arm64-v8a|armeabi-v7a|x86_64) ;;
    *) echo "unknown Android ABI: $abi" >&2; exit 2 ;;
  esac
done

shopt -s nullglob
package_dir="$app/.nsh/host-android"
cached_apk="$package_dir/$mode.apk"
package_stage=
host_stage=
cleanup() {
  if [ -n "$package_stage" ]; then rm -rf "$package_stage"; fi
  if [ -n "$host_stage" ]; then rm -rf "$host_stage"; fi
}
trap cleanup EXIT

has_bundle() {
  unzip -Z1 "$1" 'assets/nsh/bundle.nshc' >/dev/null 2>&1
}

if $no_build; then
  apk="$cached_apk"
  if [ ! -f "$apk" ]; then
    # Older builds used NSH's default output directory.
    apk=
    for candidate in "$app"/.nsh/out/*.apk "$app"/.nsh/rust*/android/*.apk; do
      if { [ "$mode" = tsx ] && has_bundle "$candidate"; } ||
         { [ "$mode" = rust ] && ! has_bundle "$candidate"; }; then
        if [ -z "$apk" ] || [ "$candidate" -nt "$apk" ]; then apk="$candidate"; fi
      fi
    done
  fi
  [ -n "$apk" ] || { echo "no $mode APK under $app/.nsh: build it first" >&2; exit 1; }
else
  if [ "$mode" = tsx ] && [ ! -f "$app/$entry" ]; then
    echo "no $app/$entry: the mixed Android package needs the TSX entry" >&2
    exit 1
  fi
  source "$root/tools/ci/locked-build-env.sh"
  export JAVA_HOME=${JAVA_HOME:-/usr/lib/jvm/default}
  source "$root/tools/ci/android-ndk-env.sh"
  mkdir -p "$package_dir"
  package_stage=$(mktemp -d "$package_dir/$mode.XXXXXX")
  (cd "$app" && "$nsh" package --target android --abi "$abis" --out "$package_stage" "$entry")
  apks=("$package_stage"/*.apk)
  [ ${#apks[@]} -eq 1 ] || { echo "expected one APK under $package_stage" >&2; exit 1; }
  apk=${apks[0]}
fi

if { [ "$mode" = tsx ] && ! has_bundle "$apk"; } ||
   { [ "$mode" = rust ] && has_bundle "$apk"; }; then
  echo "$apk does not match the requested $mode mode" >&2
  exit 1
fi

# Stage the complete pair before replacing the previous Gradle inputs.
mkdir -p "$(dirname "$out")"
host_stage=$(mktemp -d "$(dirname "$out")/nsh.XXXXXX")
unzip -q "$apk" 'assets/nsh/*' -d "$host_stage"
[ -s "$host_stage/assets/nsh/app.json" ] || { echo "$apk is missing NSH app metadata" >&2; exit 1; }
if [ "$mode" = tsx ] && [ ! -s "$host_stage/assets/nsh/bundle.nshc" ]; then
  echo "$apk has an empty NSH bundle" >&2
  exit 1
fi
for abi in "${target_abis[@]}"; do
  unzip -q "$apk" "lib/$abi/*.so" -d "$host_stage"
  [ -s "$host_stage/lib/$abi/libnsh.so" ] || { echo "$apk is missing libnsh.so for $abi" >&2; exit 1; }
done
mv "$host_stage/lib" "$host_stage/jniLibs"
# APK entries use a fixed timestamp. Gradle can reuse a cached hash when
# the new entry has that timestamp and the same size as its predecessor.
find "$host_stage" -type f -exec touch {} +
rm -rf "$out"
mv -T "$host_stage" "$out"
host_stage=
if ! $no_build; then
  mv -f "$apk" "$cached_apk"
fi
echo "synced $mode host from $(basename "$apk"):"
find "$out" -type f | sed "s#$out/##"
