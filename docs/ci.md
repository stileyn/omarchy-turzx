# CI and the Isolated Build Path

The public repository keeps `Project checks` on GitHub-hosted `ubuntu-24.04`
for every pull request and for pushes to `main`. It does not contain a
self-hosted runner label and cannot route a public pull request to the local
machine. This preserves independent access control for the local build.

## Current Public CI

`Project checks` runs the existing locked checks and the explicit Rust builds.
External, fork and Dependabot pull requests use the same GitHub-hosted path as
trusted pull requests. A public workflow change cannot select a local runner
because the public repository has no local runner registration.

## Proposed Private Build Repository

A trusted build for a public revision will use a separate private repository.
The private repository has its own repository-level runner and is not readable
or writable from the public repository.

The proposal has these responsibilities:

| Component | Responsibility |
| --- | --- |
| Public repository | Runs `Project checks` for all changes, records the exact public SHA, and requires normal review |
| Private build repository | Owns the self-hosted runner, the disposable VM lifecycle and the trusted build workflow |
| GitHub App | Installed only on the public repository; permissions limited to `contents: read`, `pull_requests: read`, `checks: write`, and the implicit metadata read |
| Private repository secret | Stores the App private key; it is never exposed to the public repository or a pull request |
| Host provisioner credential | Registers the private repository runner from outside the guest; it is not available to pull-request code |

The trusted build is started manually by the repository owner with a public pull
request number and its full SHA. The private workflow:

1. reads the public pull request through the GitHub API;
2. checks that it is open, targets `main`, comes from this repository, and still
   points to the requested SHA;
3. checks the pull-request author against the owner-maintained allowlist stored
   only in the private repository; author association or a branch name alone is
   not enough;
4. fetches `refs/pull/<number>/merge` and verifies that its first parent is the
   current `main` SHA and its second parent is the pull-request head SHA; a
   missing or conflicted test merge fails the run instead of building the head;
5. starts a fresh KVM guest and a just-in-time runner;
6. checks out the verified merge commit into the guest;
7. runs the locked checks and the explicit release build;
8. posts an `Isolated build` check/status for the merge SHA with the App;
9. destroys the guest after success, failure or cancellation.

For a push to `main`, the same workflow first verifies that the requested SHA is
the current protected `main` commit, then builds that merge result. A separate
post-merge build records the exact `main` SHA; a successful pull-request build
is not reused for the merged commit.

The public pull request cannot change the private workflow, obtain its runner
label or read its App secret. The public repository does not use
`pull_request_target` to execute pull-request code.

The `Isolated build` check is an owner policy, not a universal required check:
a globally required check would also block external pull requests, which cannot
use the private runner. `Project checks` remains required for every change, and
the owner decides whether a trusted change also needs the private check before
merging. The check is bound to the merge SHA, so a later base update requires a
new run.

The App has no permission to create repositories, register runners, read
secrets, modify contents, packages, actions or administration. The App is
installed on the public repository only.

| GitHub App permission | Level | Why |
| --- | --- | --- |
| Metadata | read (implicit) | Required by GitHub |
| Contents | read | Check out the public merge commit |
| Pull requests | read | Verify the PR, base, head repository and head SHA |
| Checks | write | Publish `Isolated build` for the verified merge SHA |

No organization, administration, secrets, actions, packages, issues, deployments
or workflow permissions are requested.

## Isolation

The private runner is a just-in-time or `--ephemeral` runner with a repository
scope. It must run in a newly created Linux x86-64 KVM virtual machine. The
build user is unprivileged and the guest has:

- no host home, host checkout, SSH keys or container socket;
- no Omarchy session, USB device or local-network access;
- outbound access only to GitHub Actions and dependency sources;
- bounded CPU, memory, disk and time;
- no cache, workspace or disk reuse between jobs;
- no host identifiers, user paths, tokens or local environment in logs.

## Failure, Cancellation and Rollback

- A missing runner leaves the job queued; it is not a success.
- Cancelling a job destroys the guest and its disk. The next job starts clean.
- A timeout, spawn failure, missing tool, failed check or failed build is a
  failed job. Warnings are not converted into success.
- The public `Project checks` result remains independent. A cancelled or
  absent private run cannot mark it successful.
- To roll back, stop and deregister the private runner, destroy remaining
  guests and disable the App installation. The public repository continues
  with GitHub-hosted checks and no local labels.

## Infrastructure Approval List

The following changes require explicit owner approval before execution:

- create the private build repository and enable Actions there;
- create a GitHub App with `contents: read`, `pull_requests: read` and
  `checks: write`, installed only on the public repository;
- store the App private key as a secret in the private repository;
- register a repository-scoped JIT/ephemeral runner in the private repository
  using a host provisioner credential kept outside the guest;
- create the KVM guest image, network allowlist and CPU/memory/disk/time limits;
- configure the required `Project checks` check and the owner policy for
  `Isolated build`;
- grant the host operator the minimum permission to manage the runner lifecycle.

No repository, App, runner, VM, secret or system setting is created by this
change.

## Verification Status

The public `Project checks` path is implemented and tested on GitHub-hosted
infrastructure. The private repository, App, runner registration and VM are not
created. The following require separate approval and are not claimed as tested:

- private repository creation and App installation;
- JIT/ephemeral runner registration;
- guest isolation from host files, sockets, USB and local network;
- cancellation cleanup and missing-runner behaviour;
- the private `Isolated build` run and its status;
- rollback from the private path to GitHub-hosted checks.

Until that approval is recorded, no system settings are changed and no local
runner is registered.
