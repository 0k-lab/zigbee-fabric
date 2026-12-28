# Contributing

Start with the [hardware-free test](../README.md#try-it-without-hardware)
and the [open work](development.md). The [source map](../crates/README.md)
and [test guide](../tools/README.md) point to the relevant components.

Fork the repository, create a branch from `main` and open a pull request
against `main`. A draft is fine while you gather evidence. For a larger
change, describe your use case in an issue first so others can help
define a small testable result.

GitHub Actions checks Linux amd64 and arm64 on pull requests. Changes
to firmware and shared radio code also trigger the ESP32-S3 build.
Check the failing step before rerunning a job. A maintainer may need
to approve the first run from a fork. Pull requests need no release
credentials, device keys or connected hardware.

For a bug report, include the revision, platform, steps, expected result
and observed behavior. For hardware, add the exact model, board revision,
firmware versions and how you ruled out a direct radio path.

Keep a pull request focused. Include a regression test when possible,
list the commands you ran and distinguish simulation from physical results.
Use isolated networks and synthetic credentials. Remove device identifiers,
addresses, keys and tokens from examples and logs.

Maintainers review the diff, tests and compatibility before merging.
Merging runs CI again. Only a maintainer pushing a [release tag](../tools/README.md#linux-alpha-archives)
starts the prerelease draft workflow. Publication is a separate manual step.

Report [security issues privately](SECURITY.md). Contributions follow
the [project license](../LICENSE) unless explicitly stated otherwise.
Retain applicable [third-party notices](licenses.md).
