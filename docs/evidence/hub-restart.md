# Slot 2 restart boundaries

2026-12-14. A host simulation passed for the existing [Linux AP](hub-ap.md)
and its external supervisor protocol. No hardware, live credentials, init
system or UART was used in this simulation.

The [subsequent physical transfer](linux-ap.md#physical-transfer) changed
the restart check. It now covers the six records with the original snapshot
retired in place of the active snapshot, plus `router.upstream/pan.state`.
Only the new AP binary may resume that state.

The December 25 [supervisor revision](#recovery-after-a-new-boot)
adds a separate path after abrupt power loss. The original clean-stop
procedure below still applies to planned maintenance.

## When restart is safe

The hub uses OpenRC. Order the AP after the production services without
requesting their startup. This also lets the AP finish shutting down
first. Run the site guard under the original unprivileged account. Keep
the original coordinator [fence](handover.md) permanently in force.
Neither the coordinator nor the other AP needs a restart.

1. Capture the identity of the running guard and its log while it holds
   the original lock. A separately approved handoff requests a stop using
   a unique marker. Require `AP_IDLE`, a clean guard exit and no active
   or fault marker. Never consume someone else's stop request.
2. Record a durable digest of the six enrolled records after checking
   private permissions, binding, snapshot seal, nonzero counters and
   [transport floor](hub-transport.md). Only this clean state permits
   a new start. Refuse partial files and changed records.
3. Wait up to twelve checks for service readiness. Run the pinned guard's
   preflight and the [binary's](../../crates/ziggurat-server/src/bin/ziggurat-ap.rs)
   `--check`. Consume the permission durably **before** launching the guard
   once. It rechecks ownership, services, UART, GPIO and retired state.
   The binary verifies the idle radio, restores both security counters and
   commits [fresh leases](hub-counters.md) before starting Zigbee.
4. Require `AP_STARTED` and `AP_HEALTH`. Check the coordinator's authenticated
   peer counters, inventory and a fresh route separately. A process heartbeat
   alone cannot prove connectivity. For a planned shutdown wait for the
   guard to verify idle and renew the permission from the new checkpoint.

A crash, power cut during operation, foreign stop, ambiguous exit or
incomplete checkpoint blocks automatic restart. Preserve all markers
and current records. Establish exclusive ownership, actual radio state
and latest committed counters independently before recovery. Never
reset a floor, reissue the original kit or restore a stale disk image.
A digest on the same disk cannot detect rollback of the entire disk.
This original scheme provided no unattended recovery after abrupt power loss.

## Host check

Darwin arm64, Python 3.15.2, base `47e237d`. The site-specific OpenRC file,
controller, tests and staging script stay in the ignored lab workspace.
From the repository root on the lab Mac run
`sh .local/pilot/boot/stage.sh`. This checks shell syntax and runs
`python3 -B -m unittest -v test_controller.py` in the script directory,
then stages the controller and unit locally with SHA-256 hashes.

Four tests passed using temporary records, file locks and a synthetic
child process. They exercised two consecutive clean stops and starts,
a child crash, foreign stop, stale ownership, tampered records,
uncommitted writes and a changed snapshot with a valid seal.

## Live handoff

2026-12-14 UTC, SMHUB Essential, [Slot 2 build](hub-ap.md) `a01af0c`.
At 15:32:45–50 the existing detached guard stopped cleanly, logged
`AP_IDLE` and `guard idle`, and handed off a verified checkpoint.
At 15:33:54 `rc-service slot2-guard start` launched the enrolled AP.
The NWK and APS reservations advanced from 2568/2048 to 3619/3072.
The guest verified both AP tables and [fresh traffic](stability.md).
The operator ran `rc-update add slot2-guard default` and checked
`rc-update show default` and guard health. No production service was
restarted. A full OpenRC shutdown and boot remain untested because the
hub shares power and an OS with the production radio.

## Interrupted cleanup

On 2026-12-14, base `ceb3342`, the same host check passed six tests
with a staged supervisor update. If shutdown was interrupted after
publishing the clean-stop permission, startup can finish removing
its matching shutdown markers under both locks. The six-file digest
must still match. A pending permission, foreign request, active owner,
fault or changed checkpoint blocks cleanup. This update was tested
locally only. It cannot resume after power loss during radio operation.

## December 24 blocked start

**Physical observation.** After the [power outage](stability.md#december-24-power-loss),
the supervisor logged `PRECHECK` followed by `FAILED manual review required`.
The prior run had no final `AP_IDLE` or `guard idle`. On December 25
the pinned controller returned status 1. The `running`, `ready` and
`active` markers remained, without an `armed` ticket. Neither the
controller nor guard held its exclusive lock. No AP process was visible.
These conditions block startup before the supervisor launches the radio
guard. The log's November modification time conflicted with uptime and
guest evidence. Use log order and the guest timeline for this event.

The [December 15 binary](linux-ap.md#physical-transfer), guard and
controller matched their pins on Linux 6.18.17-patch21 riscv64,
Python 3.14.6. The binding, retired seal, transport floor and PAN checksum
verified. Saved AP NWK / APS limits were 182618 / 7168. The guest's
authenticated Slot 2 RX high stayed at 218969 below the AP TX reservation
of 221184. SLZB RX at the guest advanced from 286182 to 286204 between
15:45:46 and 15:46:16 UTC. See [read-only checks](stability.md#december-24-power-loss).

These checks established internal consistency only. They could not prove
that the entire AP directory was current or that the radio was idle.
The supervisor remained blocked at this checkpoint. No stop ticket was
issued and no UART was opened.

## December 25 SMHUB update

**Physical observation after an owner-installed update.** The hub
reported Buildroot SMHUB `1.0.3.beta1` (previously recorded as `1.0.2`),
Linux 6.18.17-patch21 riscv64 and Python 3.14.6. Uptime places boot near
15:59:26 UTC. The OpenRC service remained executable and enabled in
the default runlevel. Its SHA-256, the supervisor, guard, helper scripts
and [AP binary](linux-ap.md#physical-transfer) matched the lab copies.
The startup log gained exactly two lines, `PRECHECK` and
`FAILED manual review required`, with a last write at 16:00:02 UTC.
The earlier unclean-stop markers survived. The AP process remained
absent. This update exercised startup from an already blocked state.
It did not test an upgrade from a running AP.

The three required OpenRC services reported started. A separate
import-only check of the GPIO and flasher modules timed out at 10 s,
then passed in 40.15 s with a 50 s allowance. The supervisor gives the
entire guard preflight 50 s. Measure that step during approved recovery.
This boot stopped before that step. No GPIO or UART was opened.

Before and after the update the AP NWK / APS limits, transport TX
reservation and RX high were unchanged. The binding, retired seal,
transport floor and PAN checksum passed again. Guest Slot 2 RX stayed at
218969, while SLZB RX advanced from 286204 to 286545. The coordinator,
client, observer and broker retained their December 24 start times.
The two post-boot surveys at 16:00 and 16:05 UTC returned SLZB tables
in 138 and 132 ms. Both Slot 2 queries failed. Eight ZCL frames were
observed between 15:59:26 and 16:07 UTC. No device leave was logged.

Same [Mac, checkout and owner sessions](stability.md#december-24-power-loss).
From the repository root on December 25, repeat the private read-only
checks below. The `update` guest query covers 15:45–16:07 UTC. The
`details` query checks current state and retains the earlier historical
cutoff for the daily extract.

```sh
rtk proxy python3 -B .local/pilot/check-dec25/review.py check details
rtk proxy python3 -B .local/pilot/check-dec25/review.py pve details
rtk proxy python3 -B .local/pilot/check-dec25/review.py check update
rtk proxy python3 -B .local/pilot/check-dec25/review.py pve update
```

## Recovery after a new boot

**Installed December 25, 16:16 UTC.** Only the site supervisor changed
on SMHUB 1.0.3.beta1. The former supervisor lacked a boot identifier.
The operator confirmed that no state had been restored. The original
guard's read-only preflight returned `AP_BINDING_OK` in 40.6 seconds.
The guest still reported Slot 2 RX high 218969. Under both supervisor
and guard locks the installer matched the current records to the
previously captured digest and preserved the old markers for review.
This authorized one start from the exact reviewed files. No PAN file,
counter, AP executable or radio firmware was replaced.

On subsequent starts the supervisor applies these checks.

1. After `AP_STARTED` and `AP_HEALTH`, store the kernel boot ID,
   a random stop token, NWK and APS reservations, transport TX limit
   and RX high. Bind this record to the current run's starting digest.
2. After a power cut, require a **different Linux boot ID**, a complete
   healthy-run record, exclusive locks and no fault, shutdown request,
   partial write or conflicting clean-stop permission. Require all four
   values to meet or exceed the recorded lower bounds. A same-boot crash
   still requires review.
3. Run the installed [AP checks](linux-ap.md#ownership) and compare
   the files again under lock. Allow 110 seconds for preflight. Retire
   the former run's readiness before releasing its other markers. Require
   a new health report before allowing a later recovery. Clean shutdown
   still uses the exact final digest.

The [deployed AP](../../coordinator/src/ap.rs) at `0fbf263` checks
radio idle and identity before network startup. [Storage](../../coordinator/src/store.rs)
syncs the state file and directory before publishing higher limits.
The [transport](../../crates/ziggurat-phy-zloe/src/psk.rs) commits its
own reservations and replay state. Recovery assumes durable storage
and no restore. Startup lower bounds cannot detect every rollback
within a run or rollback of the whole disk. Keep uncertain state offline.

**Simulation.** On the same Mac with Python 3.15.2 and Rust 1.100.1,
working tree at `2429345`, seven private tests passed with a mock
guard, including two successive boot changes, four counter regressions,
conflicting markers and changes during preflight. The separate
[cold AP test](linux-ap.md#cold-ap-restart) on the current Rust sources
advanced NWK / APS from 2 / 0 to 4098 / 4096 and confirmed the first
post-restart payload in 1.077 s. This did not exercise the installed
Rust binary or a new physical power cut. From the root with the
[offline prerequisites](../../tools/README.md#integration-tests) run

```sh
rtk proxy python3 -B .local/pilot/power/test_power.py
cargo test --offline --locked --manifest-path coordinator/Cargo.toml --features linux-ap --bin fabric-coordinator tests::router::cold_ap_restart -- --exact --nocapture
```

The private site record retains the deployment pins and commands.
The Rust log is `build/slot2-cold-20261225.log`.

## First reviewed start

**Physical observation, December 25, 2026.** The first OpenRC start
after supervisor installation was manual. The 17:20 UTC survey
still lacked a Slot 2 table. The hub logged `PRECHECK`, `AP_BINDING_OK`,
`AP_STARTED` and 14 new health reports by 17:32:21. Its readiness
record was created at 17:25:29 and matched the current Linux boot ID.
OpenRC reported the AP and all three required services started.

At 17:25:41 UTC the SLZB returned its table
in 130 ms and Slot 2 in 138 ms. The observer recorded a complete
snapshot for each of the six devices at 17:25:42. The hub listed both
plugs and the LED controller. All four known next hops were still SLZB.
Neighbor visibility alone cannot establish device delivery through Slot 2.

The next survey at 17:30:41 UTC also completed for all six devices.
SLZB responded in 135 ms and Slot 2 in 246 ms. The summary at 17:31:07
contained two complete and 286 incomplete surveys per device. Earlier
failures remain in the rolling counts. This was a supervised start from
reviewed state on the current boot. No new power cut, re-pairing or
endpoint command was requested.

| Saved limit or receive high | Before start | 17:31 UTC | 17:32 UTC |
| --- | ---: | ---: | ---: |
| Slot 2 NWK / APS | 182618 / 7168 | 186714 / 11264 | 186714 / 11264 |
| Slot 2 transport TX limit | 221184 | 225280 | 225280 |
| Slot 2 RX from guest | 197634 | 210044 | 210046 |
| Guest RX from Slot 2 | 218969 | 221277 | 221278 |
| Guest RX from SLZB | 286701 | 287934 | 287935 |

Both directions advanced. The guest verified two authenticated sessions,
the original PAN and Trust Center, six device identities and the transfer
replay floors. Its coordinator, client, broker and observer retained their
December 24 start times. No join, rejoin or leave was logged between the
supervisor installation and the 17:32:23 check.

Same site and software as above. From the checkout root use the
[pinned observer reader](stability.md#december-25-recovery-check).
Private snapshots `pilot-summary-20261225T172411Z.json`,
`pilot-summary-20261225T172547Z.json`, `pilot-summary-20261225T172619Z.json`
and `pilot-summary-20261225T173107Z.json` span both surveys.
With the owner's SSH sessions, run the following private checks from
the root. The first two read live state. Repeat them for the deltas.
The third compares current guest state with the transfer baseline.

```sh
rtk proxy python3 -B .local/pilot/power/site.py status
rtk proxy python3 -B .local/pilot/check-dec25/review.py pve resume
rtk proxy python3 -B .local/pilot/check-dec25/review.py pve details
```
