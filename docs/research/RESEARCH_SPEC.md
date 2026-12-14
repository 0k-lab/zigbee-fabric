# Zigbee Fabric — Phase 0 technical feasibility specification

> Historical brief. See [development status](../development.md) for current work
> and [test records](../evidence/README.md) for results.

## 1. Objective and scope

Determine whether Zigbee Fabric can be built using public interfaces, accessible hardware, and an inexpensive physical proof of concept (PoC). Investigate competing architectures and validate the decisive software integration points as far as possible without hardware. Produce an evidence-backed decision before purchasing hardware. Production firmware, UI, and management-plane development are outside Phase 0.

Repository and workspace initialization precede research execution. Begin Phase 0 execution when the persistent Goal is activated.

## 2. Product vision and constraints

Build a distributed Zigbee network with Ethernet as its primary infrastructure backbone. The administration experience should be similar in concept to UniFi access points. Zigbee wireless mesh links can be unreliable and hard to troubleshoot in buildings with reinforced concrete walls. SMLIGHT's ZREL is a related product to investigate as prior art. The design should meet the user experience below. [SMLIGHT ZREL introduction](https://smlight.tech/articles/introducing-zrel)

- Buy multiple identical Ethernet/PoE-enabled devices and connect them to existing Ethernet infrastructure.
- Automatically discover and adopt new access points. Manage and troubleshoot the network centrally.
- Maintain one logical Zigbee network and pair standard devices near any access point.
- Prefer Ethernet for infrastructure communication and preserve conventional Zigbee wireless mesh operation.
- Avoid dedicated coordinator-to-repeater RF hops, permanently assigned Master/Remote pairs, and additional hardware next to the coordinator.
- Require no modifications to standard Zigbee end devices.

Infrastructure nodes must be physically identical and run the same firmware. Configuration or orchestration assigns their logical roles. Distinct Zigbee protocol roles are compatible with identical hardware and firmware. A single logical Zigbee coordinator and Trust Center are acceptable. The design does not require multiple simultaneously active coordinators in the same PAN.

Application-layer aggregation of independent Zigbee PANs may be evaluated as a fallback. The core design and acceptance tests require one logical Zigbee network.

## 3. Initial hardware candidate

Investigate two SMLIGHT SLZB-06Mg24 units first. The preferred PoC budget is approximately US$70 for two identical all-in-one Ethernet/PoE devices. No hardware has been purchased. Compare alternatives against the same requirements. [SLZB-06Mg24 product listing](https://smartlight.me/prystroyi-rozumnoho-budynku/zigbee-prystroi/slzb-06mg24)

Verify the expected EFR32MG24 Zigbee SoC, ESP32 network/application MCU, Ethernet PHY, PoE, inter-MCU UART, and independent programmability. Treat each as a hypothesis until supported for the exact device and hardware revision.

## 4. Sources and prior art

Check each seed for accessibility, relevance, revision, and license. Follow references and independently find primary sources. Record unavailable or superseded material and identify replacements where possible.

| Source | Initial question |
| --- | --- |
| [SMLIGHT ZREL introduction](https://smlight.tech/articles/introducing-zrel) | What does the deployed Ethernet extension do at RF, Zigbee, and Ethernet layers? |
| [SMLIGHT developer organization](https://github.com/smlight-dev) and [SLZB-06 firmware repository](https://github.com/smlight-dev/slzb-06-firmware) | What hardware and firmware are documented and available to build or replace? |
| [darkxst Silicon Labs firmware builder](https://github.com/darkxst/silabs-firmware-builder) | Is there reproducible third-party firmware for the exact target and evidence that it runs? |
| [Silicon Labs Simplicity SDK](https://github.com/SiliconLabs/simplicity_sdk) and [Gecko SDK](https://github.com/SiliconLabs/gecko_sdk) | Which relevant components, headers, binary libraries, and board configurations are publicly available? |
| [Zigbee2MQTT](https://github.com/Koenkk/zigbee2mqtt) and [zigbee-herdsman](https://github.com/Koenkk/zigbee-herdsman) | What coordinator adapters and protocol behaviors does Zigbee2MQTT expect? |
| [zigpy](https://github.com/zigpy/zigpy) and [bellows](https://github.com/zigpy/bellows) | What host stack and adapter capabilities can ZHA use? |
| [Espressif ESP Zigbee SDK](https://github.com/espressif/esp-zigbee-sdk) | Which host, device, and radio interfaces are public and maintainable? |
| Official Silicon Labs Zigbee, EmberZNet, RAIL, and EZSP documentation | What APIs and integration points are supported, and which layers own radio and MAC responsibilities? |
| Official IEEE 802.15.4 documentation | What frame formats, acknowledgment deadlines, and radio behaviors apply? |
| Texas Instruments Z-Stack documentation | Which platform and stack interfaces could support a competing implementation? |
| Relevant open-source IEEE 802.15.4 radio and networking implementations | What stack boundaries, frame access, and local timing mechanisms are available? |

Survey existing products, research papers, patents, open-source projects, and prior implementations of Zigbee over Ethernet, distributed coordinators, remote MAC interfaces, and virtual radio networks. Compare what each actually demonstrates with the one-PAN and RF isolation requirements. Respect applicable licenses and intellectual property restrictions.

## 5. Protocol behavior and placement

For each mechanism, identify protocol obligations, state owner, ingress and egress, timing limits, and behavior across RF overlap, Ethernet delays and failures, and restart. Determine which operations each radio node must perform locally and which can safely cross Ethernet.

| Mechanisms | Questions to resolve |
| --- | --- |
| PHY and MAC abstraction, alternative MAC interfaces, IEEE 802.15.4 frame transmission and reception | Where are frames filtered, timed, transmitted, delivered, and reported? What frame and metadata access exists? |
| MAC acknowledgements, retries, and timing | Which hardware or firmware responds locally? What deadlines and metadata apply? An Ethernet round trip must never substitute for a time-critical local RF acknowledgement. |
| Neighbor discovery, network formation, NWK routing and route discovery, and source routing | Can the stack represent wired adjacency and consistent routing costs while conventional RF neighbors, routes, and source routes continue working? |
| Network association and rejoining, distributed pairing, Trust Center communication, and short address allocation | How does an end device join and rejoin via each local zone? Who admits the device, allocates or tracks addresses, and authenticates it across the backbone? |
| Security frame counters, network keys, and link keys | Where does security state live and persist? Which components encrypt, decrypt, and enforce replay protection across zones, partitions, and restarts? |
| Parent-child relationships, sleepy end device polling, and indirect transmission | Which node owns child state, queued data, and poll response timing? What traffic can that node obtain asynchronously over Ethernet? |
| Broadcast propagation, duplicate suppression, overlapping RF coverage, packet ordering, and retransmission | How do the RF mesh and wired path interact? What scope and lifetime prevent duplicates and loops? Which ordering and delivery properties are necessary? |
| Network partitions and recovery | What remains available in an isolated zone? How do routes, queues, child state, and counters recover safely when Ethernet returns or a node reboots? |

## 6. Architecture candidates

Evaluate each candidate independently. Explain how it would meet the physical acceptance criteria, what public interfaces it uses, the smallest decisive experiment, and its limitations.

### A. Native virtual MAC on EFR32MG24

Use the existing Zigbee stack with an alternative MAC transport over UART, ESP32, and Ethernet. Inspect actual SDK implementation where available, public headers, library symbols, build configurations, and registration paths. Investigate outgoing packet redirection, incoming packet injection, MAC interface registration, transmit completion callbacks, representation of virtual neighbors, and integration with the existing routing engine. Determine whether called APIs can actually compile, link, and participate in normal routing on the selected stack configuration. Treat `sl_zigbee_redirect_outgoing_message_handler` as a research lead.

### B. Ethernet-backed Zigbee routers

Determine whether standard Zigbee router firmware can establish logical Ethernet-backed routing relationships without a complete custom MAC implementation. Verify whether the design can keep one PAN, allow distributed joining, support standard end devices, and move data between zones without direct infrastructure RF communication.

### C. Host-based Zigbee stack with distributed radio processors

Evaluate moving more stack functionality to a host or network MCU and operating multiple remote radio processors. Determine whether existing RCP protocols and host implementations expose sufficiently low-level interfaces and metadata for this topology. Identify which time-critical MAC operations must remain local to each radio.

### D. Alternative hardware and SDKs

Compare relevant platforms from Texas Instruments, Espressif, Silicon Labs, and independently identified alternatives. Compare the accessibility, documentation, and long-term maintainability of the required stack interfaces and the availability and cost of suitable all-in-one hardware.

### E. Other approaches

Independently identify simpler or more reliable approaches. Compare them against the same one-PAN, standard-device, physical hardware, and Ethernet-backbone criteria. Document multi-PAN aggregation only as a fallback.

## 7. SLZB-06Mg24 verification

Record the exact revision and evidence scope for each property.

- EFR32MG24 part number, flash, and RAM.
- ESP32 model and memory capacity, Ethernet PHY model, and PoE configuration.
- Hardware revisions, schematics, pinouts, UART pin mapping, and available hardware flow control.
- Bootloader configuration, firmware signing and encryption requirements, and support for custom GBL installation.
- SWD accessibility and documented debug-lock status.
- Factory firmware restoration and ESP32 and EFR32 firmware build procedures.
- Licensing, redistribution, and modification constraints.

Locate evidence that independently compiled third-party firmware runs on this exact model. Distinguish standard NCP replacement from execution of a substantially modified Zigbee stack application. For each remotely unverified property that could change the decision, prepare a precise manufacturer question asking for the applicable hardware revision or firmware version. Record unknown properties explicitly.

## 8. Software experiments before hardware

Set up an isolated, reproducible development environment. Support an Apple Silicon Mac workstation via suitable containers or Linux build environments when needed. Record host architecture, target, SDK and toolchain versions, immutable revisions or image digests where available, and exact commands.

After activation, perform the following where technically possible and document blockers for experiments that cannot be run.

1. Download, pin, and inspect relevant SDKs and build toolchains.
2. Build an unmodified baseline Zigbee application, a minimal custom coordinator or NCP application, and a minimal custom router application.
3. Check required callbacks and symbols, SDK compile and link support, alternative MAC registration, and receive-frame injection.
4. Build minimal experimental firmware around the most promising integration points. Inspect binaries, linker maps, memory consumption, and unresolved symbols.
5. Implement a minimal host-side transport prototype if it tests a credible design. Check framing, routing, duplicate suppression, ordering, and recovery from connection loss using isolated tests, simulation, or mocks as appropriate.

Label the evidence supporting every important claim. A claim can have several forms of evidence.

| Evidence | Meaning |
| --- | --- |
| Documented capability | A cited standard, manual, or public interface describes the capability. |
| Source-level verified capability | The relevant behavior, call path, configuration, or symbol is verified at a pinned source or SDK revision. |
| Successfully compiled and linked capability | A reproducible target build resolves and includes the integration point. |
| Simulated runtime behavior | A repeatable simulation or mock exercised the described behavior under recorded conditions. |
| Physically validated behavior | A controlled test on the specified hardware observed the claimed behavior. |

Record build results and failures as observed. Hardware behavior requires physical evidence. Do not modify production smart-home infrastructure or flash existing devices.

## 9. Compatibility

Evaluate standard Zigbee 3.0 end devices, conventional Zigbee routers, battery-powered sleepy end devices, Zigbee2MQTT preferably without upstream changes, ZHA where technically feasible, and existing Ethernet and VLAN infrastructure. Determine how the logical coordinator would expose conventional EZSP or another supported interface. Verify where the distributed transport can remain transparent to Zigbee2MQTT. Evaluate parent selection, rejoining, and roaming according to actual end device behavior. Do not promise Wi-Fi-like roaming.

## 10. Physical PoC acceptance

Design a repeatable test for two identical Ethernet/PoE units and representative standard end devices. At minimum, the experiment must demonstrate all of the following.

- Both infrastructure nodes are on one logical Zigbee network, with one acting as the logical coordinator and the second extending the network through Ethernet.
- There is no usable direct RF path between the infrastructure nodes. Ethernet is the only viable infrastructure path between the isolated RF zones.
- Standard Zigbee devices can join near either node.
- A device in the remote zone can exchange application messages with the logical coordinator.
- One Zigbee2MQTT instance recognizes devices joined in both zones.

Define how to establish and verify RF isolation in both directions and exclude accidental wireless routes through other devices. Identify appropriate packet captures, UART logs, Ethernet traces, and Zigbee observations. Include a negative control with the Ethernet data path interrupted and an observable check after recovery.

Plan follow-on tests for sleepy end devices, Ethernet disconnection and reconnection, node reboot, overlapping RF coverage, broadcast loops and duplicates, packet loss and latency, persistence after restart, and adoption of a third node. Keep advanced features out of the minimum PoC unless they are essential to prove the architecture.

## 11. Deliverables

| Deliverable | Contents |
| --- | --- |
| `README.md` | Project overview and vision |
| `AGENTS.md` | Project-specific engineering and research instructions |
| `RESEARCH_SPEC.md` | Research requirements and acceptance criteria |
| `docs/research/` | Technical findings and sources |
| `docs/evidence/` | Reproduction steps, observations, and experiment results |
| `docs/architecture/` | Architecture candidates, diagrams, and comparisons |
| `docs/hardware/` | Hardware analysis and compatibility matrix |
| `docs/adr/` | Architecture decision records |
| `experiments/` | Isolated technical experiments |
| `firmware/` | Experimental firmware when justified |
| `tools/` | Reproducible build and diagnostic tooling |
| `tests/` | Automated tests |
| `PROGRESS.md` | Checkpoints and remaining work |
| `RISKS.md` | Technical risks and blockers |
| `FEASIBILITY_REPORT.md` | Final decision with supporting evidence |
| `POC_PLAN.md` | Physical PoC setup, procedure, controls, and acceptance criteria |
| `HARDWARE_RECOMMENDATION.md` | Purchasing recommendation, budget, and dependencies |

Record source URLs, SDK versions, commit hashes, exact commands, build outcomes, and relevant log excerpts. Link every important technical claim to supporting evidence.

## 12. Decision criteria

Choose one final project verdict after weighing the candidates and evidence.

| Verdict | Criteria |
| --- | --- |
| **GO** | A credible design meets the core vision. Concrete evidence supports the essential software integration points. Applicable experimental builds succeed. Remaining uncertainties can reasonably be resolved using inexpensive PoC hardware. The scope of a GO is authorization for a hardware experiment. |
| **CONDITIONAL GO** | A promising design has a specific blocker that must be resolved before purchasing hardware or starting implementation. State the blocker and the evidence needed to clear it. |
| **NO-GO** | Available public interfaces, accessible hardware, and project constraints make the design impractical, or the work needed is disproportionate. An individual candidate's NO-GO still leaves other candidates to investigate. |

Record the verdict, reasons, evidence levels, and unresolved uncertainties. Physical validation remains a separate acceptance gate.

## 13. Research operating rules

- Work autonomously and iteratively. Challenge assumptions in this specification and avoid favoring a predetermined outcome.
- Prioritize technical risk, primary sources, and reproducible experiments. Use parallel research agents when supported and beneficial.
- Investigate alternative architectures when a candidate fails. Keep detailed evidence and concise progress checkpoints. Record contradictory evidence and unsuccessful experiments.
- Limit implementation to experiments needed to answer feasibility questions. Do not purchase hardware, require paid services, or start production UI or management-plane development.
- Respect hardware security controls and license restrictions. Record unknowns and stop when further progress depends on hardware or unavailable proprietary information.
