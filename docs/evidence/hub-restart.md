# Slot 2 restart boundaries

2026-12-14. A host simulation passed for the existing [Linux AP](hub-ap.md)
and its external supervisor protocol. No hardware, live credentials, init
system or UART was used in this simulation.

The [subsequent physical transfer](linux-ap.md#physical-transfer) changed
the restart check. It now covers the six records with the original snapshot
retired in place of the active snapshot, plus `router.upstream/pan.state`.
Only the new AP binary may resume that state.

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
This scheme provides no unattended recovery after abrupt power loss.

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
