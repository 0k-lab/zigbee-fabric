# Zigbee Fabric lab quick start

[Українською](quick-start.uk.md) · [Radio installation](radios.md) · [Debian systemd](../integrations/systemd/README.md)

Start with a **new lab PAN**, one spare **SLZB-06Mg24U** and one noncritical
device. For a second zone we recommend a second standalone SLZB. That
keeps your working hub intact. Using its internal radio requires separate
firmware, exclusive UART access and a service on the hub. If you choose
[SMHUB Essential Slot 2](radios.md#smhub-essential-slot-2), read its
instructions before initialization.

You can check the entire host with no AP plugged in. The AP will
show no recent data until you commission it. A stock Zigbee serial adapter
cannot join Fabric as an Ethernet AP.

```text
Home Assistant ── existing MQTT broker ── bundled Zigbee2MQTT
                         │                        │ loopback WS 9999
                         │                Linux coordinator ── UDP 19790 ── AP(s) ))) devices
                         │                        │
                         │                    observer
                         │                        │ journal
                         └── read-only MQTT ── panel on 127.0.0.1:8787
```

The coordinator owns the PAN, keys and counters. Zigbee2MQTT owns names,
interviews, MQTT and Home Assistant discovery. The observer requests
neighbor and routing tables every five minutes. The optional panel reads
the journal and subscribes to MQTT. Opening it sends no radio requests.

## 1. Choose the host and addresses

- Use a dedicated native Linux amd64 or arm64 host with Docker Engine,
  Compose v2 or later and a persistent local filesystem. A trusted operator
  needs Docker access. Use a normal non-root login. Compose uses the host
  network so the coordinator can bind the actual LAN address and its
  privileged client socket can stay on loopback. Do not publish that socket.
  Docker Desktop port forwarding will not give the container the LAN IP.
  A [Debian 13 VM or LXC](../integrations/systemd/README.md) with systemd
  is another option. Pick one owner for the PAN.
- Reserve distinct private IPv4 addresses for Linux and each AP. Allow
  UDP 19790 in both directions between those addresses only. Reserve
  local TCP 9999 and 8787. Synchronize host and browser clocks.
- Use an existing broker and a new topic prefix. Give the client read and
  write access under that prefix. Use `mqtts://` with a trusted certificate
  or a trusted isolated LAN. Never run two bridges on one prefix.
- Choose a unique coordinator EUI and obtain the first radio's actual
  hardware EUI from its inventory or [radio check](radios.md#identify-the-radio).
  Each is 16 lowercase hex digits without `0x`. Choose an unused four-digit
  AP short address in 0001–fff7. The new network uses channel 25.
  Replace every sample identity and address below before testing hardware.

## 2. Prepare the matching package

Download `zigbee-fabric-linux-amd64.tar.gz` or `zigbee-fabric-linux-arm64.tar.gz`
and `SHA256SUMS` from the same [alpha release](https://github.com/0k-lab/zigbee-fabric/releases).
For a fresh U r1.73, also get the [SLZB kit](radios.md#download-the-s3-image).
The kit supplies the S3 USB image. Only the MG24 needs a local build for
a standard fresh install. No compiler is needed on the Linux host.

<details>
<summary>Optional Linux build from source</summary>

Follow the [Linux prerequisites](../tools/README.md#linux-alpha-archives). With
Rust 1.100.1, Node 24, npm, musl-tools, OpenSSL, Python 3.12+, Docker and
the archive tools installed, run from the repository root on native Linux.

```sh
arch=amd64                         # arm64 on an ARM host
case "$arch" in
  amd64) rustup target add x86_64-unknown-linux-musl ;;
  arm64) rustup target add aarch64-unknown-linux-musl ;;
esac
cargo fetch --locked
cargo fetch --locked --manifest-path coordinator/Cargo.toml
sh tools/test-client.sh
sh tools/package-linux.sh "$arch"
cd build/release
sha256sum "zigbee-fabric-linux-$arch.tar.gz" > SHA256SUMS
```

</details>

Check the archive against the trusted manifest before extraction.
Keep the extracted package outside your source tree in a private,
permanent directory. The Compose project stores its live data there.

```sh
umask 077
arch=amd64                         # match the archive
grep "  zigbee-fabric-linux-$arch.tar.gz$" SHA256SUMS | sha256sum -c -
mkdir -m 700 "$HOME/fabric-lab"
tar -xzf "zigbee-fabric-linux-$arch.tar.gz" -C "$HOME/fabric-lab"
cd "$HOME/fabric-lab/zigbee-fabric-linux-$arch"
sha256sum -c SHA256SUMS
cd docker
```

### Quick setup for a standalone SLZB

For a fresh directory, replace the host IP, AP IP, AP EUI, short address
and broker settings. Use a dedicated topic and the [read-only panel account](#4-start-the-local-panel).
The script generates a locally administered coordinator EUI, builds the
image, initializes the PAN and starts Compose. Enter the bridge password
first, then the panel password. Neither password belongs on the command
line. Add `--ha` for HA discovery with the permissions below.

```sh
sh setup.sh 10.2.3.4 --router-ip 10.2.3.5 --router-eui 0200000000000002 \
  --router-nwk 3141 --mqtt-server mqtts://broker.example.org:8883 \
  --mqtt-user fabric --base-topic fabric_lab --panel-user fabric-view
```

After startup check `docker compose ps`, the MQTT topics in step 3 and
[the panel](http://127.0.0.1:8787/). Continue at [step 5](#5-connect-the-ap-and-first-device).
Omit `--panel-user` to skip the panel. Keep the generated `.env`,
`panel.json` if present and `state/` together. For subsequent starts run
`docker compose up -d`. If setup stops after provisioning, preserve the
directory and inspect the logs before taking any recovery action.

### Manual setup with a chosen coordinator EUI

Instead of running the script, use the following commands and steps 3–4.

```sh
mkdir -m 700 state
cat > .env <<ENV
FABRIC_UID=$(id -u)
FABRIC_GID=$(id -g)
FABRIC_IPV4=10.2.3.4
FABRIC_EUI=0200000000000001
ENV
docker compose build coordinator
```

The image uses the package's verified coordinator, Node runtime, patched
Zigbee2MQTT and observer. The build context excludes local state and
credentials. The image contains no MQTT broker or radio firmware.

## 3. Create the PAN once

From the extracted `docker/` directory, run the following **once**. Use
your AP identity and broker settings. Enter the password at the prompt.
Omit `--mqtt-user` only for an anonymous broker. Add `--ha` to enable HA
discovery if the broker also permits discovery writes to `homeassistant/#`
and reads from `homeassistant/status`.

```sh
docker compose run --rm init \
  --router-eui 0200000000000002 --router-nwk 3141 --router-ip 10.2.3.5 \
  --mqtt-server mqtts://broker.example.org:8883 --mqtt-user fabric \
  --base-topic fabric_lab
docker compose up -d
docker compose ps
docker compose logs --tail 20 coordinator zigbee2mqtt observer
```

Expect `Ready` with one registered AP, `Zigbee2MQTT started!` and a new
`state/observer/observations.jsonl`. The AP count confirms enrollment only.
Use your MQTT client to check `fabric_lab/bridge/state` for `online` and
`fabric_lab/bridge/info` for the coordinator EUI, channel 25 and closed
admission. Never post the full bridge info or private journal publicly.

| Directory | Owner and contents |
| --- | --- |
| `state/pan/` | Linux coordinator state and per-AP issuance records. The subdirectory named by the AP EUI contains its one-time kit. Keep `linux.state` on the coordinator. |
| `state/z2m/` | Zigbee2MQTT configuration, broker password and device database. The placeholder network key belongs to the managed adapter. Leave it unchanged. |
| `state/observer/` | Observer identity and rotating journal. The panel mounts this directory read-only. |

## 4. Start the local panel

Create `panel.json` alongside `compose.yaml` with mode 0600. Use a separate
read-only account. Grant read access to `fabric_lab/bridge/state`,
`fabric_lab/bridge/devices` and each device's
`fabric_lab/<friendly_name>/availability`. Names may include slashes.
The broker must allow subscriptions to these topics. No write access is needed.

```json
{
  "server": "mqtts://broker.example.org:8883",
  "base_topic": "fabric_lab",
  "user": "fabric-view",
  "password": "replace locally"
}
```

```sh
chmod 600 panel.json
docker compose --profile panel up -d
curl -fsS http://127.0.0.1:8787/stats
```

Open [the panel](http://127.0.0.1:8787/) on the host. From a workstation,
run `ssh -N -L 8787:127.0.0.1:8787 operator@10.2.3.4` and use the same URL.
The HTTP endpoint trusts local users. Keep it off the LAN. For custom AP
labels add an `ap_names` object mapping IDs in `stats.points` to room names
and restart the panel. UA/EN is remembered by the browser.

Zigbee2MQTT availability is opt-in. Without availability publications,
devices show **Unknown**. To enable it, stop `zigbee2mqtt`, set
`availability: {enabled: true}` in its existing `configuration.yaml`
(use JSON syntax if the file is still JSON), then start the service.
Zigbee2MQTT may ping active devices. The panel itself never does.
A table reply can arrive via a different AP. Look at the last ingress
time separately. Observer data older than 330 seconds is stale.

## 5. Connect the AP and first device

On a fresh SLZB U install the MG24 RCP first, then the `u-public`
ESP32-S3 image. The [direct setup](evidence/esp-port.md#fresh-slzb-u) has
passed host tests and awaits a physical trial. Never write a full image
to an enrolled AP. Follow the [radio guide](radios.md) using the issued directory in
`state/pan/`. Confirm an authenticated packet via the AP and a fresh
table reply. Until then leave pairing closed. For another AP follow
[offline issuance and enrollment](operations.md#transferred-pan) with
the same coordinator, a new EUI, a new short address and a distinct IP.
The [SMHUB procedure](radios.md#smhub-essential-slot-2) has extra constraints.

Use an authenticated MQTT client with non-retained publications. Subscribe
to `fabric_lab/bridge/response/permit_join`, `fabric_lab/bridge/devices`
and the target's state topic before sending requests.

| Step | MQTT topic | Payload or check |
| --- | --- | --- |
| Open all routers for one minute | `fabric_lab/bridge/request/permit_join` | `{"time":60}`. Wait for an OK response. |
| Pair a spare lamp or plug | `fabric_lab/bridge/devices` | Put it in pairing mode near the AP. Wait for interview success and note its exact friendly name. |
| Close admission immediately | `fabric_lab/bridge/request/permit_join` | `{"time":0}`. Confirm `permit_join` is false in bridge info. |
| Request a fresh state if supported | `fabric_lab/<friendly_name>/get` | `{"state":""}`. Check for a new, non-retained message on `fabric_lab/<friendly_name>`. |
| Check both directions | Device and HA | Operate the physical switch and check its report. For a safe test load use an absolute state command and verify it independently. |

In Home Assistant add the MQTT integration for the **same broker**.
If discovery was enabled, check the new entity, availability and physical
feedback before migrating automations. The Fabric panel is read-only.

## 6. Stop, restart or diagnose

```sh
docker compose --profile panel logs --tail 50
docker compose --profile panel down
docker compose --profile panel up -d
```

Omit the profile if the panel is unused. The coordinator requires an
explicit start after host reboot or unexpected exit. Inspect the logs
and resolve any storage or identity errors first. Avoid restart loops.
Preserve `.env`, `panel.json` and the entire state tree. Never run
`init` on a used setup, restore an older counter image, clone an active
PAN or remove its live directory. [Recovery limits](operations.md#cold-coordinator-backup)
apply to every deployment. The Debian release switch and rollback tools
operate on systemd installations only.

| Symptom | First check |
| --- | --- |
| Coordinator fails to start | Does the Linux host actually own the configured IP? Is port 19790 or 9999 occupied? Check the owner and permissions of the original state directory. |
| Zigbee2MQTT fails to connect | Check broker TLS, credentials, ACLs and the adapter bundled with this build. |
| AP registered but silent | Verify radio firmware, address, peer, UDP firewall, power and the first authenticated exchange. |
| Panel inventory unknown | Check the read account, base topic, retained bridge messages and matching coordinator identity. |
| State arrived but request failed | Inspect `missing=`, `zcl=matched` and APS errors. Check the physical state before sending another command. |

See the [clean-host rehearsal](evidence/install.md#compose-and-the-lab-panel)
for the tested configuration and its limits.
