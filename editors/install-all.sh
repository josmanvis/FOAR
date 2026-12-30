#!/usr/bin/env bash
set -euo pipefail

# Install FOAR syntax highlighting and register `.foar` as the default language
# across detected editors on this machine (Zed, VS Code, Cursor, Windsurf, Vim, Neovim).

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

# 1. Zed
"${SCRIPT_DIR}/zed/install.sh"

ZED_SETTINGS="${HOME}/.config/zed/settings.json"
if [[ -f "${ZED_SETTINGS}" ]] && command -v node >/dev/null 2>&1; then
  node -e '
const fs = require("node:fs");
const p = process.argv[1];
let text = fs.readFileSync(p, "utf8");
// Remove "foar" from any non-FOAR file_types arrays (e.g. legacy "Rust": ["foar", "fsl"])
const lines = text.split("\n");
let inFileTypes = false;
let hasFoarEntry = false;
for (let i = 0; i < lines.length; i++) {
  if (/"file_types"\s*:\s*\{/.test(lines[i])) inFileTypes = true;
  if (inFileTypes && /"FOAR"\s*:/.test(lines[i])) hasFoarEntry = true;
  if (inFileTypes && !/"FOAR"\s*:/.test(lines[i]) && /"foar"/.test(lines[i])) {
    lines[i] = lines[i]
      .replace(/"foar"\s*,\s*/g, "")
      .replace(/,\s*"foar"/g, "")
      .replace(/"foar"/g, "");
  }
  if (inFileTypes && /^\s*\}/.test(lines[i])) inFileTypes = false;
}
text = lines.join("\n");
if (!hasFoarEntry && /"file_types"\s*:\s*\{/.test(text)) {
  text = text.replace(/("file_types"\s*:\s*\{\s*\n)/, "$1    \"FOAR\": [\"foar\"],\n");
}
fs.writeFileSync(p, text);
' "${ZED_SETTINGS}"
  echo "Updated ${ZED_SETTINGS} to default .foar files to FOAR."
fi

# 2. VS Code / Cursor / Windsurf (TextMate extension + files.associations)
install_vscode_compat() {
  local name="$1"
  local ext_dir="$2"
  local settings_file="$3"

  if [[ -d "$(dirname "${ext_dir}")" ]] || [[ -d "$(dirname "${settings_file}")" ]]; then
    mkdir -p "${ext_dir}"
    ln -sfn "${SCRIPT_DIR}/vscode" "${ext_dir}/foar-language"
    echo "Installed ${name} extension: ${ext_dir}/foar-language"

    if command -v node >/dev/null 2>&1; then
      mkdir -p "$(dirname "${settings_file}")"
      node -e '
const fs = require("node:fs");
const p = process.argv[1];
let data = {};
if (fs.existsSync(p)) {
  try {
    data = JSON.parse(fs.readFileSync(p, "utf8"));
  } catch {
    process.exit(0);
  }
}
data["files.associations"] = { ...(data["files.associations"] || {}), "*.foar": "foar" };
fs.writeFileSync(p, JSON.stringify(data, null, 4) + "\n");
' "${settings_file}"
      echo "Set *.foar -> foar default in ${settings_file}"
    fi
  fi
}

if [[ "$(uname -s)" == "Darwin" ]]; then
  install_vscode_compat "VS Code"  "${HOME}/.vscode/extensions"   "${HOME}/Library/Application Support/Code/User/settings.json"
  install_vscode_compat "Cursor"   "${HOME}/.cursor/extensions"   "${HOME}/Library/Application Support/Cursor/User/settings.json"
  install_vscode_compat "Windsurf" "${HOME}/.windsurf/extensions" "${HOME}/Library/Application Support/Windsurf/User/settings.json"
else
  install_vscode_compat "VS Code"  "${HOME}/.vscode/extensions"   "${XDG_CONFIG_HOME:-${HOME}/.config}/Code/User/settings.json"
  install_vscode_compat "Cursor"   "${HOME}/.cursor/extensions"   "${XDG_CONFIG_HOME:-${HOME}/.config}/Cursor/User/settings.json"
  install_vscode_compat "Windsurf" "${HOME}/.windsurf/extensions" "${XDG_CONFIG_HOME:-${HOME}/.config}/Windsurf/User/settings.json"
fi

# 3. Vim & Neovim native package install
if command -v vim >/dev/null 2>&1; then
  mkdir -p "${HOME}/.vim/pack/foar/start"
  ln -sfn "${SCRIPT_DIR}/vim" "${HOME}/.vim/pack/foar/start/foar"
  echo "Installed Vim syntax package: ${HOME}/.vim/pack/foar/start/foar"
fi

if command -v nvim >/dev/null 2>&1 || [[ -d "${XDG_CONFIG_HOME:-${HOME}/.config}/nvim" ]]; then
  NVIM_PACK="${XDG_DATA_HOME:-${HOME}/.local/share}/nvim/site/pack/foar/start"
  mkdir -p "${NVIM_PACK}"
  ln -sfn "${SCRIPT_DIR}/vim" "${NVIM_PACK}/foar"
  echo "Installed Neovim syntax package: ${NVIM_PACK}/foar"
fi
