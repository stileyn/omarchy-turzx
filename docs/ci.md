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
| Status GitHub App | Installed only on the public repository; permissions limited to `contents: read`, `pull_requests: read`, `checks: write`, and the implicit metadata read |
| Runner provisioning GitHub App | Installed only on the private repository with repository `Administration: write`; creates and removes JIT runner configurations and cannot access the public repository |
| Private repository secret | Stores the status App private key; it is never exposed to the public repository or a pull request |
| Host provisioner | Runs the VM lifecycle and uses the provisioning App from outside the guest; its credential is not available to pull-request code |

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
8. posts an `Isolated build` check run for the merge SHA with the status App;
9. destroys the guest after success, failure or cancellation.

For a push to `main`, the same workflow first verifies that the requested SHA is
the current protected `main` commit, then builds that merge result. A separate
post-merge build started by the owner records the exact `main` SHA; a successful
pull-request build is never reused for the merged commit.

The public pull request cannot change the private workflow, obtain its runner
label or read either App key. The public repository does not use
`pull_request_target` to execute pull-request code.

## Check Run Contract

The status App reports through the Checks API. It does not use legacy commit
statuses, and the private workflow does not create check runs with
`GITHUB_TOKEN`.

| Field | Contract |
| --- | --- |
| Name | `Isolated build`; unique in the repository |
| `head_sha` | The exact built commit: the verified `refs/pull/<number>/merge` commit for a pull request, or the exact protected `main` commit after merge |
| Status | `in_progress`, then `completed` with `success`, `failure`, `cancelled` or `timed_out` |
| `external_id` | Public pull request number, private workflow run ID and built SHA |
| Source | The status App; branch protection selects it as the expected source when the owner requires this check |

GitHub evaluates the test merge commit when that commit has a status; otherwise
it evaluates the head commit. Reporting on the merge SHA is what makes the
result cover the merge result instead of the unmerged head. A check created by
an external GitHub App is not subject to the workflow-event restriction that
applies to checks created by workflow jobs.

A new base commit changes `refs/pull/<number>/merge`. The old check stays
attached to the old SHA and does not satisfy the new merge commit, so a new run
is required; the owner must not treat the earlier success as current. Before it
completes with `success`, the workflow re-reads the PR head, the base branch and
`refs/pull/<number>/merge`. If any changed during the build, it completes as
`cancelled` with the reason and does not report success for a stale result. A
check run left incomplete becomes `stale` after 14 days, and a required check
must have completed successfully in the repository within the past seven days.

The `Isolated build` check is an owner policy, not a universal required check:
a globally required check would also block external pull requests, which cannot
use the private runner. `Project checks` remains required for every change, and
the owner decides whether a trusted change also needs the private check before
merging.

The status App cannot create repositories, register runners, read secrets,
modify contents, packages, actions or administration. It is installed on the
public repository only.

| Status App permission | Level | Why |
| --- | --- | --- |
| Metadata | read (implicit) | Required by GitHub |
| Contents | read | Check out the public merge commit |
| Pull requests | read | Verify the PR, base, head repository and head SHA |
| Checks | write | Publish `Isolated build` for the verified commit |

No organization, administration, secrets, actions, packages, issues,
deployments or workflow permissions are requested for the status App.

The runner provisioning App is separate. GitHub requires repository
administration permission for
`POST /repos/{owner}/{repo}/actions/runners/generate-jitconfig`, so that App has
repository `Administration: write` on the private repository only. It has no
access to the public repository and no check-writing permission. The two Apps
are never combined into one credential. A short-lived App installation token is
preferred to a long-lived personal access token because it is attributable and
expires automatically.

## Isolation

The private runner is a just-in-time runner with repository scope. The host
provisioner resolves the repository's default runner group, requests the JIT
configuration, and passes it to the guest over a dedicated virtio-serial port.
The configuration is a short-lived credential and is never placed in cloud-init
user data, the kernel command line, console logs, artifacts, the repository or
the public pull request. GitHub removes the runner after one job. The runner
must run in a newly created Linux x86-64 KVM virtual machine. The build user is
unprivileged and the guest has:

- no host home, host checkout, SSH keys or container socket;
- no Omarchy session, USB device or local-network access;
- outbound access only to GitHub Actions and dependency sources;
- bounded CPU, memory, disk and time;
- no cache, workspace or disk reuse between jobs;
- no host identifiers, user paths, tokens or local environment in logs.

## Failure, Cancellation and Rollback

- A missing runner leaves the job queued. GitHub keeps the job queued for up to
  24 hours and then fails it; it never becomes a success, and the required check
  stays incomplete.
- Cancelling the private workflow cancels the check run as `cancelled`, deletes
  the JIT runner if it was registered, and destroys the guest and its disk. The
  next job starts clean.
- A timeout, spawn failure, missing tool, failed check or failed build is a
  failed check run. Warnings are not converted into success, and a skipped or
  neutral conclusion is not used for a trusted build.
- The public `Project checks` result remains independent. A cancelled or absent
  private run cannot mark it successful.
- To roll back, stop the private workflow, delete any registered runner, destroy
  remaining guests, revoke the provisioning App installation, remove the
  `Isolated build` policy and disable the status App installation. The public
  repository continues with GitHub-hosted checks and no local labels.

## Infrastructure Approval List

The following changes require explicit owner approval before execution. They are
not performed by this change.

Repository and GitHub settings:

- create a private build repository (proposed name `omarchy-turzx-build`) under
  the same owner and enable Actions there;
- create the status App with the permissions above, install it only on the
  public repository, and store its private key as a secret in the private
  repository;
- create the runner provisioning App with repository `Administration: write`,
  install it only on the private repository, and keep its private key on the
  host outside the guest;
- add the trusted-author allowlist to the private repository;
- register the disposable JIT runner in the private repository and confirm the
  unique labels;
- configure `Project checks` as the universal required check and, if desired,
  `Isolated build` as an owner-policy required check with the status App as the
  expected source.

Host and virtual machine:

- install KVM/QEMU, the guest image tooling and the runner provisioning service
  with administrator rights;
- create the guest image, storage pool and a dedicated service account;
- create the virtual network and egress allowlist for GitHub Actions domains and
  dependency sources, and block host, LAN, USB and session access;
- set CPU, memory, disk and wall-clock limits and a no-reuse policy;
- configure cancellation so that terminating the private workflow destroys the
  guest, disk and runner registration;
- run the trusted-author, merge-result, isolation, cancellation, missing-runner,
  post-merge and rollback tests and record their results on the public PR.

No repository, App, runner, VM, secret or system setting is created by this
change.

## Verification Status

The public `Project checks` path is implemented and tested on GitHub-hosted
infrastructure. The private repository, both Apps, runner registration and VM
are not created. The following require separate approval and are not claimed as
tested:

- private repository creation and installation of both Apps;
- JIT runner registration and its deletion after one job;
- guest isolation from host files, sockets, USB and local network;
- cancellation cleanup, missing-runner behaviour and check-run conclusions;
- the private `Isolated build` run and its status;
- post-merge build of the exact `main` SHA;
- rollback from the private path to GitHub-hosted checks.

Until that approval is recorded, no system settings are changed and no local
runner is registered.
