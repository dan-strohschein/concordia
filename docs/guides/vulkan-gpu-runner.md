# The real-GPU Vulkan runner

The `vulkan-gpu` workflow (`.github/workflows/vulkan-gpu.yml`, M8 8.12) runs every suite on a real
Vulkan GPU under strict validation: the Vulkan backend, the renderer, the whole workspace and the
gates. CI's `vulkan` workflow uses lavapipe, Mesa's CPU renderer, which hid real-hardware bugs (an
exit crash, a GI miscompile on NVIDIA, the swapchain path). This guide sets up a Linux machine with
a GPU as the workflow's self-hosted runner.

## Safety first: this repository is public

A self-hosted runner executes whatever a job tells it to, as the account it runs under. On a
public repository, a pull request from a fork can add its own workflow file that targets the
runner's labels, and pull-request runs use the pull request's version of the workflows. So:

1. **Require approval for outside contributors' workflow runs.** Settings → Actions → General →
   "Approval for running fork pull request workflows from contributors" → **Require approval for
   all external contributors**. Never approve a run you haven't read.
2. **Run the runner as its own unprivileged account**, never your own. Your account can read your
   SSH keys, the `gh` token, the git-ignored `private/` folder and everything else in your home.
   The runner's account needs only its own home, the GPU (the `video` and `render` groups) and an X
   server it starts itself (`xvfb-run`).
3. **The workflow starts only by hand** (`workflow_dispatch`, which needs write access to the
   repository). `repo_hygiene::vulkan_gpu_workflow_runs_on_the_self_hosted_gpu_only_on_demand`
   fails if it ever gains `pull_request`, `push`, `schedule` or other automatic triggers.
4. **Stop the runner when you don't need it** (`sudo systemctl stop` the service below). It only
   has to be online while a run you started is going.

## Setup (Ubuntu or Debian)

**One command:** `tools/gpu-runner/setup.sh`, run as yourself (it calls `sudo`). It refuses to
run unless your `gh` is logged in and the approval setting above is on, then does everything
below: packages, the account, its tools, GitHub's runner (checking its SHA-256 against the
release's published one), registration with a one-hour token fetched by your `gh` (the runner
account never holds your credentials), and the service. `tools/gpu-runner/setup.sh --remove`
undoes it. The manual steps, for reference or another distribution:

As yourself, with `sudo`:

```sh
# Build tools, Vulkan, the validation layers, Xvfb and the audio and gamepad (udev) headers the workspace needs.
sudo apt-get install -y --no-install-recommends build-essential cmake clang pkg-config \
  libasound2-dev libudev-dev libvulkan1 mesa-vulkan-drivers vulkan-validationlayers vulkan-tools xvfb \
  libxcursor1 libxrandr2 libxi6 libxkbcommon-x11-0 curl git jq

# The runner's own account, with GPU access and nothing else.
sudo useradd --create-home --shell /bin/bash concordia-runner
sudo usermod -aG video,render concordia-runner
```

As `concordia-runner` (`sudo -iu concordia-runner`), install the user-level tools:

```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --default-toolchain none
. ~/.cargo/env
curl -LsSf https://get.nexte.st/latest/linux | tar zxf - -C ~/.cargo/bin
curl --proto '=https' --tlsv1.2 -sSf https://just.systems/install.sh | bash -s -- --to ~/.cargo/bin
cargo install --locked wasm-tools
```

Then register the runner. Get a registration token (valid for an hour) from Settings → Actions →
Runners → New self-hosted runner, or as yourself with
`gh api -X POST repos/dan-strohschein/concordia/actions/runners/registration-token -q .token`.
Download the runner from the same page, then, as `concordia-runner`:

```sh
./config.sh --url https://github.com/dan-strohschein/concordia --token <token> \
  --name "$(hostname)-vulkan-gpu" --labels vulkan-gpu --work _work --unattended
```

Install it as a service (as yourself, from the runner's folder):

```sh
sudo ./svc.sh install concordia-runner
sudo ./svc.sh start
```

The runner adds the `self-hosted`, `linux` and `x64` labels itself; the workflow also needs
`vulkan-gpu`. Check with `cargo run -q -p concordia-cli -- gpu-probe --backend vulkan --require-m1`
as `concordia-runner`: it must name your GPU, not llvmpipe.

## Running it

Actions → vulkan-gpu → Run workflow, or `gh workflow run vulkan-gpu --ref <branch>`. The optional
`filter` input narrows the workspace run (a nextest filter expression). Failed golden comparisons
are uploaded as the `golden-vulkan-gpu` artifact. The runner keeps `target/` between runs, so later
runs only rebuild what changed; `just prune-builds` there frees space.

## Removing it

Settings → Actions → Runners → the runner → Remove (or `./config.sh remove --token <token>`), then
`sudo ./svc.sh uninstall` and `sudo userdel -r concordia-runner`.
