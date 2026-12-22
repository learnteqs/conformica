# Security policy

Conformica runs untrusted e-learning packages on your machine, so we take security reports seriously. Thank you for helping keep it and its users safe.

## Supported versions

Conformica has not had a stable (1.0) release yet. Security fixes go into the latest code on `main` and the most recent release, if there is one. Older pre-1.0 releases are not patched.

| Version | Supported |
|---|---|
| `main` / latest release | Yes |
| Older pre-1.0 releases | No |

## Reporting a vulnerability

**Please don't report security problems in public issues, pull requests, or discussions.**

Report them privately through GitHub instead:

1. Go to the repository's **Security** tab.
2. Choose **Report a vulnerability**.
3. Fill in the form.

Only the maintainers can see the report.

### What to include

- What the problem is and what an attacker could do with it (for example, escape the content sandbox, read or write files outside the package workspace, or make network requests).
- The Conformica version or commit, and your operating system.
- Steps to reproduce it. A minimal package that triggers it helps most. Please build one yourself rather than sending courseware that you don't have the rights to share.
- Any logs, screenshots, or proof-of-concept code.

## What to expect

Conformica is maintained by a small team, so we can't promise fixed response times. We aim to:

- confirm that we received your report,
- tell you whether we can reproduce it and how we plan to fix it,
- keep you updated until it's fixed, and
- credit you in the release notes if you'd like.

Please give us a reasonable amount of time to release a fix before you share details publicly.

## Scope

In scope: the Conformica desktop app and the code in this repository, including package ingestion (zip handling, manifest parsing), the sandboxed content frame, the embedded SCORM runtime as Conformica configures it, and report export.

Out of scope: vulnerabilities in third-party dependencies that are already publicly known (please report those upstream), and problems that need an attacker who already controls your machine.
