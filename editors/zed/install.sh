#!/usr/bin/env bash
set -euo pipefail

# Build the FOAR Tree-sitter grammar to WebAssembly and install the Zed dev
# extension locally (works offline / before pushing to GitHub).
#
# Usage:
#   ./editors/zed/install.sh              # build foar.wasm (if needed) and symlink into Zed
#   ./editors/zed/install.sh --build-only # only compile editors/zed/grammars/foar.wasm
#   ./editors/zed/install.sh --rebuild    # force recompiling foar.wasm and symlink into Zed

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
GRAMMAR_DIR="$(cd "${SCRIPT_DIR}/../tree-sitter-foar" && pwd)"
WASM_OUT="${SCRIPT_DIR}/grammars/foar.wasm"
WASI_SDK_VERSION="34"

BUILD_ONLY=false
REBUILD=false
for arg in "$@"; do
  case "${arg}" in
    --build-only) BUILD_ONLY=true ;;
    --rebuild)    REBUILD=true ;;
    *)
      echo "Unknown option: ${arg}" >&2
      echo "Usage: $0 [--build-only] [--rebuild]" >&2
      exit 1
      ;;
  esac
done

detect_platform() {
  local os arch
  os="$(uname -s)"
  arch="$(uname -m)"
  case "${os}:${arch}" in
    Darwin:arm64)  echo "arm64-macos" ;;
    Darwin:x86_64) echo "x86_64-macos" ;;
    Linux:aarch64) echo "arm64-linux" ;;
    Linux:x86_64)  echo "x86_64-linux" ;;
    *)
      echo "Unsupported platform: ${os}/${arch}" >&2
      exit 1
      ;;
  esac
}

zed_extensions_dir() {
  case "$(uname -s)" in
    Darwin) echo "${HOME}/Library/Application Support/Zed/extensions/installed" ;;
    Linux)  echo "${XDG_DATA_HOME:-${HOME}/.local/share}/zed/extensions/installed" ;;
    *)
      echo "Unsupported OS for automatic Zed install: $(uname -s)" >&2
      exit 1
      ;;
  esac
}

find_or_download_wasi_clang() {
  local candidates=()
  if [[ -n "${WASI_SDK_PATH:-}" ]]; then
    candidates+=("${WASI_SDK_PATH}/bin/clang")
  fi
  candidates+=(
    "${HOME}/Library/Application Support/Zed/extensions/build/wasi-sdk/bin/clang"
    "${XDG_DATA_HOME:-${HOME}/.local/share}/zed/extensions/build/wasi-sdk/bin/clang"
    "${XDG_CACHE_HOME:-${HOME}/.cache}/foar-wasi-sdk-${WASI_SDK_VERSION}/bin/clang"
  )

  for c in "${candidates[@]}"; do
    if [[ -x "${c}" ]]; then
      echo "${c}"
      return 0
    fi
  done

  local platform cache_root url tmp_tgz tmp_dir extracted
  platform="$(detect_platform)"
  cache_root="${XDG_CACHE_HOME:-${HOME}/.cache}/foar-wasi-sdk-${WASI_SDK_VERSION}"
  url="https://github.com/WebAssembly/wasi-sdk/releases/download/wasi-sdk-${WASI_SDK_VERSION}/wasi-sdk-${WASI_SDK_VERSION}.0-${platform}.tar.gz"

  echo "Downloading wasi-sdk ${WASI_SDK_VERSION}.0 (${platform}) to ${cache_root}..." >&2
  mkdir -p "$(dirname "${cache_root}")"
  tmp_tgz="${cache_root}.tar.gz.tmp"
  tmp_dir="${cache_root}.extract.tmp"
  rm -rf "${tmp_tgz}" "${tmp_dir}"

  curl -fSL "${url}" -o "${tmp_tgz}"
  mkdir -p "${tmp_dir}"
  tar -xzf "${tmp_tgz}" -C "${tmp_dir}"
  rm -f "${tmp_tgz}"

  extracted="$(find "${tmp_dir}" -mindepth 1 -maxdepth 1 -type d | head -n 1)"
  rm -rf "${cache_root}"
  mv "${extracted}" "${cache_root}"
  rm -rf "${tmp_dir}"

  echo "${cache_root}/bin/clang"
}

if [[ ! -f "${GRAMMAR_DIR}/src/parser.c" ]]; then
  echo "Missing ${GRAMMAR_DIR}/src/parser.c — regenerate with: (cd ${GRAMMAR_DIR} && npx tree-sitter-cli generate --abi 14)" >&2
  exit 1
fi

if [[ "${REBUILD}" == "true" ]] || [[ ! -f "${WASM_OUT}" ]] || [[ "${GRAMMAR_DIR}/src/parser.c" -nt "${WASM_OUT}" ]]; then
  CLANG="$(find_or_download_wasi_clang)"
  mkdir -p "$(dirname "${WASM_OUT}")"

  echo "Compiling FOAR Tree-sitter grammar to ${WASM_OUT}..."
  "${CLANG}" \
    -fPIC -shared -Os \
    -Wl,--export=tree_sitter_foar \
    -Wl,--max-memory=4294967296 \
    -o "${WASM_OUT}" \
    -I "${GRAMMAR_DIR}/src" \
    "${GRAMMAR_DIR}/src/parser.c"

  echo "Built ${WASM_OUT} ($(wc -c < "${WASM_OUT}" | tr -d ' ') bytes)"
else
  echo "Using up-to-date ${WASM_OUT} (pass --rebuild to force recompile)"
fi

if [[ "${BUILD_ONLY}" == "true" ]]; then
  exit 0
fi

ZED_INSTALLED_DIR="$(zed_extensions_dir)"
mkdir -p "${ZED_INSTALLED_DIR}"
LINK_PATH="${ZED_INSTALLED_DIR}/foar"

if [[ -L "${LINK_PATH}" ]]; then
  rm -f "${LINK_PATH}"
elif [[ -e "${LINK_PATH}" ]]; then
  echo "Refusing to overwrite non-symlink directory: ${LINK_PATH}" >&2
  exit 1
fi

ln -s "${SCRIPT_DIR}" "${LINK_PATH}"
echo "Installed FOAR Zed extension: ${LINK_PATH} -> ${SCRIPT_DIR}"
echo "Zed watches installed extensions automatically; open any .foar file (e.g., examples/TodoApp.foar)."
