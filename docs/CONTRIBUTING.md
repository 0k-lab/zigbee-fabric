# Contributing

Start with the [hardware-free test](../README.md#try-it-without-hardware)
and the [open work](development.md). The [source map](../crates/README.md)
and [test guide](../tools/README.md) point to the relevant components.

For a bug report, include the revision, platform, steps, expected result
and observed behavior. For hardware, add the exact model, board revision,
firmware versions and how you ruled out a direct radio path.

Keep a pull request focused. Include a regression test when possible,
list the commands you ran and distinguish simulation from physical results.
Use isolated networks and synthetic credentials. Remove device identifiers,
addresses, keys and tokens from examples and logs.

Report [security issues privately](SECURITY.md). Contributions follow
the [project license](../LICENSE) unless explicitly stated otherwise.
Retain applicable [third-party notices](licenses.md).
