#!/usr/bin/env bash
# Sets this Linux machine up as the `vulkan-gpu` workflow's self-hosted runner (M8 8.12c), as in
# docs/guides/vulkan-gpu-runner.md: system packages, a dedicated unprivileged account with GPU access,
# that account's Rust tools, GitHub's runner (checksum-verified), registration with the `vulkan-gpu`
# label, and a service. Run it as yourself (it calls sudo); your `gh` login fetches a one-hour
# registration token, so the runner account never holds your credentials.
#
#   tools/gpu-runner/setup.sh            set up and start
#   tools/gpu-runner/setup.sh --remove   stop, unregister and delete the account
#   tools/gpu-runner/setup.sh --tools-script   print the runner's tools step (for testing)
set -euo pipefail

REPO="dan-strohschein/concordia"
RUNNER_USER="concordia-runner"
RUNNER_HOME="/home/${RUNNER_USER}"
RUNNER_DIR="${RUNNER_HOME}/actions-runner"
LABEL="vulkan-gpu"

say() { printf '\n==> %s\n' "$*"; }
die() { printf 'setup: %s\n' "$*" >&2; exit 1; }
# Not `sudo -i`: it joins its arguments into one line, which breaks multi-line scripts.
as_runner() { sudo -u "$RUNNER_USER" -H bash -lc "cd ~ && $1"; }

token() { gh api -X POST "repos/${REPO}/actions/runners/${1}-token" -q .token; }

remove() {
  say "Stopping and unregistering the runner"
  if sudo test -x "${RUNNER_DIR}/svc.sh"; then
    # The runner's home is private to it (750), so svc.sh runs inside sudo.
    sudo bash -c "cd '$RUNNER_DIR' && { ./svc.sh stop || true; ./svc.sh uninstall || true; }"
    as_runner "cd '$RUNNER_DIR' && ./config.sh remove --token '$(token remove)'" || true
  fi
  say "Deleting ${RUNNER_USER}"
  sudo userdel -r "$RUNNER_USER" 2>/dev/null || true
  echo "Removed."
}

checks() {
  [[ "$(uname -s)" == Linux ]] || die "Linux only"
  [[ "$(id -un)" != "$RUNNER_USER" ]] || die "run this as yourself, not ${RUNNER_USER}"
  command -v gh >/dev/null || die "gh is needed (for the registration token)"
  gh auth status >/dev/null 2>&1 || die "log in first: gh auth login"
  local policy
  policy="$(gh api "repos/${REPO}/actions/permissions/fork-pr-contributor-approval" -q .approval_policy)"
  [[ "$policy" == all_external_contributors ]] ||
    die "fork PR runs must need approval for all external contributors (now: ${policy}); see the guide"
}

packages() {
  say "System packages"
  sudo apt-get update
  sudo apt-get install -y --no-install-recommends build-essential cmake clang pkg-config \
    libasound2-dev libudev-dev libvulkan1 mesa-vulkan-drivers vulkan-validationlayers vulkan-tools xvfb \
    libxcursor1 libxrandr2 libxi6 libxkbcommon-x11-0 curl git jq ca-certificates
}

account() {
  say "The ${RUNNER_USER} account (GPU access only)"
  if ! id "$RUNNER_USER" >/dev/null 2>&1; then
    sudo useradd --create-home --shell /bin/bash "$RUNNER_USER"
  fi
  sudo usermod -aG video,render "$RUNNER_USER"
  sudo chmod 750 "$RUNNER_HOME"
}

# The repository's pinned Rust (rust-toolchain.toml), the runner's default: `cargo install` runs
# outside the repository, where nothing else picks a toolchain.
pinned_rust() {
  grep -E '^channel' "$(dirname "${BASH_SOURCE[0]}")/../../rust-toolchain.toml" | cut -d'"' -f2
}

# The tools step's script (separate so it can be tested in a scratch HOME).
tools_script() {
  local pin
  pin="$(pinned_rust)"
  [[ -n "$pin" ]] || die "no channel in rust-toolchain.toml"
  cat <<SCRIPT
set -euo pipefail
if [[ ! -x ~/.cargo/bin/rustup ]]; then
  curl --proto "=https" --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --default-toolchain none
fi
. ~/.cargo/env
rustup toolchain install ${pin} --profile minimal
rustup default ${pin}
curl -LsSf https://get.nexte.st/latest/linux | tar zxf - -C ~/.cargo/bin
curl --proto "=https" --tlsv1.2 -sSf https://just.systems/install.sh | bash -s -- --force --to ~/.cargo/bin
command -v wasm-tools >/dev/null || cargo install --locked wasm-tools
SCRIPT
}

tools() {
  say "Rust ${RUNNER_USER:+for ${RUNNER_USER}}: the pinned toolchain, nextest, just and wasm-tools (wasm-tools builds for a few minutes)"
  as_runner "$(tools_script)"
}

runner() {
  say "GitHub's runner (checksum-verified)"
  local release version sha tarball
  release="$(curl -fsSL https://api.github.com/repos/actions/runner/releases/latest)"
  version="$(jq -r .tag_name <<<"$release" | sed 's/^v//')"
  sha="$(jq -r '.body | capture("<!-- BEGIN SHA linux-x64 -->(?<s>[0-9a-f]{64})<!-- END SHA linux-x64 -->").s' <<<"$release")"
  [[ "$sha" =~ ^[0-9a-f]{64}$ ]] || die "no published checksum for runner ${version}"
  tarball="actions-runner-linux-x64-${version}.tar.gz"
  as_runner "
    set -euo pipefail
    mkdir -p '$RUNNER_DIR' && cd '$RUNNER_DIR'
    curl -fsSL -o '$tarball' 'https://github.com/actions/runner/releases/download/v${version}/${tarball}'
    echo '${sha}  ${tarball}' | sha256sum -c -
    tar xzf '$tarball' && rm '$tarball'
  "
}

register() {
  say "Registering with the ${LABEL} label"
  local reg
  reg="$(token registration)"
  # The runner records PATH when it is configured; a service loads no profile, so cargo goes first.
  as_runner "export PATH=\"\$HOME/.cargo/bin:\$PATH\" && cd '$RUNNER_DIR' && ./config.sh --url 'https://github.com/${REPO}' --token '$reg' \
    --name '$(hostname)-${LABEL}' --labels '${LABEL}' --work _work --unattended --replace"
  say "Installing and starting the service"
  sudo bash -c "cd '$RUNNER_DIR' && ./svc.sh install '$RUNNER_USER' && ./svc.sh start"
}

verify() {
  say "The GPU as ${RUNNER_USER} sees it"
  as_runner 'vulkaninfo --summary 2>/dev/null | grep -E "deviceName|deviceType"' || true
  echo
  echo "Done. Start a run with: gh workflow run vulkan-gpu --ref <branch>"
  echo "Stop the runner when you don't need it: sudo systemctl stop 'actions.runner.*${LABEL}*'"
}

main() {
  if [[ "${1:-}" == --remove ]]; then checks; remove; exit 0; fi
  # Prints the tools step's script (to test it in a scratch HOME).
  if [[ "${1:-}" == --tools-script ]]; then tools_script; exit 0; fi
  checks
  packages
  account
  tools
  runner
  register
  verify
}

main "$@"
