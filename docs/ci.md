# CI and the Isolated Runner

The `Project checks` job keeps the same name and commands on both runner
platforms. The workflow chooses the runner before the job starts.

## Routing

| Event | Runner |
| --- | --- |
| Pull request from a fork, Dependabot, or another untrusted source | `ubuntu-24.04` |
| Push to `main` while `TRUSTED_RUNNER_ENABLED` is not `true` | `ubuntu-24.04` |
| Same-repository pull request while `TRUSTED_RUNNER_ENABLED` is not `true` | `ubuntu-24.04` |
| Push to `main` while `TRUSTED_RUNNER_ENABLED` is `true` | `self-hosted`, `linux`, `x64`, `omarchy-turzx` |
| Same-repository non-Dependabot pull request while `TRUSTED_RUNNER_ENABLED` is `true` | `self-hosted`, `linux`, `x64`, `omarchy-turzx` |

The repository variable `TRUSTED_RUNNER_ENABLED` defaults to unset, which keeps
the existing GitHub-hosted path. Enabling it is a separate owner decision made
after the runner registration and isolation checks are approved.

The route does not run code from forks on the local machine. A fork cannot
select labels through the workflow expression because its head repository is not
this repository. A same-repository branch is written by someone with write
access and is treated as trusted by the repository policy. Reviewers must still
inspect workflow changes in those branches.

## Trust Boundary

A self-hosted runner is not a sandbox by itself. GitHub recommends ephemeral
runners for automation and warns that persistent self-hosted runners can be
compromised by untrusted code. This repository therefore uses a local runner
only for the trusted routes above, and only after the following conditions are
met outside the pull request:

- the runner is a just-in-time or `--ephemeral` runner;
- it runs inside a newly created Linux x86-64 virtual machine with KVM;
- registration credentials stay outside the guest;
- the build user is unprivileged;
- the guest has no host home, host checkout, SSH keys, container socket,
  Omarchy session, USB device, or local-network access;
- outbound access is restricted to GitHub Actions and dependency sources;
- CPU, memory, disk and time are bounded;
- the guest and its disk are destroyed after success, failure or cancellation;
- no cache or workspace is reused between jobs;
- logs contain no host identifiers, user paths, tokens or local environment.

Workflows must not use `pull_request_target` to run pull-request code. The
trusted route is selected by the repository variable and the same-repository
condition, not by a label supplied inside the pull request.

The workflow auditor has one scoped exception for its `self-hosted-runner`
finding. It is limited to the `quality.yml` route described here and is
reviewed together with the runner registration. All other workflow checks stay
strict.

## Commands

Every runner executes the same checks:

```sh
mise install --locked
mise run check
mise run check-helper
cargo build --locked --manifest-path helper/Cargo.toml --release
```

`cargo build --locked --release` is an explicit build check; it does not publish
an artifact. `mise run check-helper` also runs locked Clippy, tests, doc tests,
rustdoc with warnings denied, cargo-deny and cargo-audit.

## Failure, Cancellation and Rollback

- A missing runner leaves the job queued; it is not a success. GitHub fails a
  queued job after its timeout, and the required `Project checks` status stays
  unsatisfied.
- Cancelling a job must destroy the virtual machine and its disk. The next job
  must start from a fresh guest, not a paused or reused one.
- A timeout, spawn failure, missing tool, failed check or failed build is a
  failed job. No warning is converted into success.
- To roll back, unset `TRUSTED_RUNNER_ENABLED`, destroy the registration and
  any remaining guests, then rerun the same revision on `ubuntu-24.04`. The
  workflow must not require the local runner for external pull requests.
- Do not move a running job between platforms. Rerun the whole job from a clean
  checkout.

## Verification Status

The routing and commands are part of this change. The local virtual machine,
runner registration, credential placement, network restrictions, cancellation
cleanup and final host rollback require system-level approval and are not
performed from this repository. Until that approval is recorded, the opt-in
variable stays unset and `Project checks` runs on GitHub-hosted infrastructure.
