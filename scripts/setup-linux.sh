#!/usr/bin/env bash
# Set up the cracker dev environment on Debian/Ubuntu-based Linux (incl. Mint).
# Idempotent: safe to re-run. Usage: scripts/setup-linux.sh [--skip-system]
#   --skip-system  skip the apt step (system libraries need sudo)
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SKIP_SYSTEM=0
[[ "${1:-}" == "--skip-system" ]] && SKIP_SYSTEM=1

APT_PACKAGES=(
  libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev
  build-essential curl wget file libxdo-dev libssl-dev pkg-config
  patchelf # AppImage bundling (npm run tauri build)
)

step() { printf '\n==> %s\n' "$*"; }

# 1. System libraries (Tauri / WebKitGTK / tray)
if [[ $SKIP_SYSTEM -eq 0 ]]; then
  missing=()
  for p in "${APT_PACKAGES[@]}"; do
    dpkg-query -W -f='${Status}' "$p" 2>/dev/null | grep -q "install ok installed" || missing+=("$p")
  done
  if ((${#missing[@]})); then
    step "Installing system packages: ${missing[*]}"
    sudo apt-get update
    sudo apt-get install -y "${missing[@]}"
  else
    step "System packages already installed"
  fi
else
  step "Skipping system packages (--skip-system)"
fi

# 2. Rust via rustup (user-local, ~/.cargo); version pinned by rust-toolchain.toml
if ! command -v rustup >/dev/null 2>&1 && [[ ! -x "$HOME/.cargo/bin/rustup" ]]; then
  step "Installing rustup"
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --default-toolchain none
fi
# shellcheck disable=SC1091
source "$HOME/.cargo/env"
step "Installing pinned Rust toolchain"
(cd "$ROOT" && rustup toolchain install) # safe to re-run

# 3. Node via nvm (user-local, ~/.nvm); version pinned by .nvmrc
export NVM_DIR="${NVM_DIR:-$HOME/.nvm}"
if [[ ! -s "$NVM_DIR/nvm.sh" ]]; then
  step "Installing nvm"
  curl -o- https://raw.githubusercontent.com/nvm-sh/nvm/v0.40.3/install.sh | PROFILE=/dev/null bash
  # Hook nvm into the shell profile only if it isn't there yet
  if ! grep -q 'NVM_DIR' "$HOME/.bashrc" 2>/dev/null; then
    cat >> "$HOME/.bashrc" <<'RC'

export NVM_DIR="$HOME/.nvm"
[ -s "$NVM_DIR/nvm.sh" ] && \. "$NVM_DIR/nvm.sh"
RC
  fi
fi
# shellcheck disable=SC1091
# nvm is not set -eu safe; relax both while it runs
set +eu
source "$NVM_DIR/nvm.sh" --no-use
step "Installing pinned Node version"
cd "$ROOT" && nvm install || { echo "nvm install failed" >&2; exit 1; }
nvm use >/dev/null
set -eu

# 4. Project dependencies (local to the repo)
if [[ -f "$ROOT/package.json" ]]; then
  step "Installing npm dependencies"
  # npm ci installs exactly what package-lock.json lists; errors are shown.
  (cd "$ROOT" && npm ci)
fi

step "Done. Open a new shell (or: source ~/.cargo/env; source ~/.nvm/nvm.sh), then: npm run tauri dev"
