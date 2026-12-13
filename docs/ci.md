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
| GitHub App | Installed only on the public repository with read access to contents and write access to checks/statuses |
| Private repository secret | Stores the App private key; it is never exposed to the public repository or a pull request |

The trusted build is started manually by the repository owner with a public pull
request number and its full SHA. The private workflow:

1. reads the public pull request through the GitHub API;
2. checks that it is open, targets `main`, comes from a branch in the public
   repository, and still points to the requested SHA;
3. starts a fresh KVM guest and a just-in-time runner;
4. checks out that exact public SHA into the guest;
5. runs the locked checks and the explicit release build;
6. posts an `Isolated build` commit status to the public SHA with the App;
7. destroys the guest after success, failure or cancellation.

The public pull request cannot change the private workflow, obtain its runner
label or read its App secret. The public repository does not use
`pull_request_target` to execute pull-request code.

The `Isolated build` status is an owner policy, not a universal required check:
a globally required status would also block external pull requests, which
cannot use the private runner. `Project checks` remains required for every
change, and the owner decides whether a trusted change also needs the private
status before merging.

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
