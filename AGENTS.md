# Zigbee Fabric engineering and research instructions

## Start a session

- Read [development status](docs/development.md) and [ADR 0009](docs/adr/0009-coordinator-placement.md) first. The pilot uses Path 1 with a standalone Linux coordinator and two Ethernet APs.
- Edit [Rust](crates/README.md), [firmware](firmware/README.md) and [Zigbee2MQTT](integrations/zigbee2mqtt/README.md) in this checkout. Run [shared checks](tools/README.md) from the root.
- Keep reusable changes and their tests together. Store site procedures, recovery helpers, network details, SDK locations and machine-specific setup under ignored `.local/`. On the lab Mac read `.local/README.md` first. A fresh checkout must work without that directory. Never clean ignored paths indiscriminately.
- Keep one repository. See the [documentation index](docs/README.md) for the original brief and supporting evidence. Record lasting findings in the current documentation. Retire superseded prototypes once their results are recorded.

## Scope and gates

- Treat [RESEARCH_SPEC.md](docs/research/RESEARCH_SPEC.md) as the Phase 0 specification. Start research execution only after the user activates the persistent Goal.
- Establish feasibility before product implementation. Start with the cheapest decisive checks on SDK integration and local radio timing. Compare the other architectures when a candidate fails. Use parallel research agents when supported and useful. Give each agent an independent question and an evidence location.
- Keep the target at one Zigbee PAN with one logical coordinator and Trust Center, standard end devices, identical infrastructure hardware and firmware, and an Ethernet path between RF-isolated zones. Treat application-layer aggregation of independent PANs as a fallback.
- Preserve local handling for timing-critical RF operations. Verify the timing and ownership of each operation against protocol and implementation evidence before designing the Ethernet path.
- Keep work off production smart-home infrastructure. Do not flash existing devices, purchase hardware, use paid services, bypass hardware security or licensing controls, or start production UI or management-plane development.
- Stop a research branch when the next decisive step needs physical hardware or unavailable proprietary information. Record the exact dependency, what would resolve it, and the impact on the decision.

## Evidence and reproducibility

- Prefer standards, vendor documentation, source pinned to a commit, and repeatable experiments. Check exact device variants and SDK configurations. A callback name, example, or vendor claim establishes only what its evidence shows.
- Record the source URL, section or symbol, revision or commit, and access date. Distinguish vendor statements, community reports, and results observed in this workspace. Preserve contradictory evidence and explain how it affects the claim.
- Use the evidence levels in the specification for each material claim. Host-side simulation and successful linking cannot establish radio behavior. Mark unknowns explicitly.
- For each run, record the environment, versions and pins, prerequisites, working directory, exact commands, result, and relevant log lines or artifact references. Use isolated and reproducible build environments. Record platform and architecture, especially when using Linux environments from Apple Silicon.
- Keep downloaded SDKs, toolchains, and generated build trees out of Git. Keep small, shareable evidence in `docs/evidence/`. Record hashes and retrieval instructions for larger artifacts. Keep secrets, Zigbee keys, and sensitive captures out of commits. Respect upstream license and redistribution terms.
- Update [development status](docs/development.md) and [open risks](docs/development.md#open-risks) at material checkpoints. Record architectural decisions in `docs/adr/` and link their supporting evidence. Keep the purchase gate and physical verdict in [hardware results](docs/hardware.md) and summarize feasibility in the [README](README.md).
