// Installed alongside zigbee-herdsman/dist/adapter/adapter.js in the lab only.
"use strict";
const {Adapter} = require("./adapter");
const Zdo = require("../zspec/zdo");
const Zcl = require("../zspec/zcl");
const {Queue} = require("../utils/queue");
const {AsyncLocalStorage} = require("node:async_hooks");
const {setTimeout: delay} = require("node:timers/promises");
const WebSocket = require("ws");

const ieee = bytes => "0x" + Buffer.from(bytes).reverse().toString("hex");
// One inventory row per possible non-coordinator unicast address. All
// other replies retain the smaller managed frame bound.
const AP_LIST = 0x7d;
// Extended APS confirmations can take 5 s + 7.68 s after handoff.
const apsVerdictMs = 15000;
const freshTableAge = 330000;
const tableLifetime = freshTableAge + 300000; // keep one missed sweep for display only
const AP_FRAME_BYTES = 5 + 10 * 0xfff7;
// Pinned modernExtend setupAttributes, direction 0, attribute 0 only.
// Boolean OnOff (0..65000 s) and uint8 CurrentLevel (5..65000 s, delta 1).
const onOffReporting = Buffer.from([0,0,0,16,0,0,232,253]);
const levelReporting = Buffer.from([0,0,0,32,5,0,232,253,1]);
// Pinned Tuya TS011F_plug_1_1 configuration. Zbeacon omits activePower.
const meterReports = new Map([
    [0x702, ["000000250500100e010100000000"]],
    [0xb04, ["000505210500100e0500","000805210500100e3200"]]
]);
function zbeaconMeter(ieeeAddr,nwk,cluster) {
    if (!meterReports.has(cluster)) return false;
    const {Device} = require("../controller/model/device");
    const device = Device.byIeeeAddr(ieeeAddr);
    return device?.modelID === "TS011F" && device.manufacturerName === "Zbeacon" &&
        device.networkAddress === nwk && Device.byNetworkAddress(nwk) === device &&
        device.getEndpoint(1)?.supportsInputCluster(cluster);
}
// Pinned modernExtend.light: uint16 ColorTemperature or CurrentX/Y,
// minimum 10 s, maximum 65000 s, change 1.
const colorReporting = [
    Buffer.from("000700210a00e8fd0100","hex"),
    Buffer.from("000300210a00e8fd0100000400210a00e8fd0100","hex")
];
const groupId = id => Number.isInteger(id) && id > 0 && id < 0xfff8;
const zdoReads = new Set([0,1,2,3,4,5,6,0x31,0x32,0x33]);
const applicationEndpoint = id => Number.isInteger(id) && id >= 1 && id <= 240;
const applicationProfile = id => Number.isInteger(id) && id > 0 && id <= 0xffff;
const broadcastAddress = id => [0xfffb,0xfffc,0xfffd,0xffff].includes(id);
const deviceId = id => /^0x[0-9a-f]{16}$/.test(id) && !["0x0000000000000000","0xffffffffffffffff"].includes(id);
function checkZcl(profile, src, cluster, data) {
    const header = Zcl.Header.fromBuffer(data);
    check(applicationProfile(profile) && applicationEndpoint(src) && Number.isInteger(cluster) &&
        cluster >= 0 && cluster <= 0xffff && (header?.isGlobal || header?.isSpecific), "Invalid application frame");
}
function lightCommand(cluster, data) {
    if (![1,17].includes(data[0])) return false;
    const cmd = data[2];
    if (cluster === 6) return data.length === 3 && cmd <= 1;
    // MoveToLevel[WithOnOff], MoveToHueAndSaturation, MoveToColorTemp,
    // MoveToColor. Only the optional zero mask and override may follow.
    const length = cluster === 8 && [0,4].includes(cmd) ? 6 :
        cluster === 0x300 && [6,10].includes(cmd) ? 7 :
        cluster === 0x300 && cmd === 7 ? 9 : 0;
    return length > 0 && (data.length === length ||
        (data.length === length + 2 && data.readUInt16LE(length) === 0));
}
function lightingRequest(cluster, data, waiter) {
    if (lightCommand(cluster,data)) return true;
    if (!waiter) return false;
    if (cluster === 4 && [1,17].includes(data[0]))
        return ((data[2] === 0 && data.length === 6 && data[5] === 0) ||
            (data[2] === 3 && data.length === 5)) && groupId(data.readUInt16LE(3));
    if (cluster !== 0x300 || ![0,16].includes(data[0])) return false;
    if (data[2] === 6) return colorReporting.some(bytes=>data.subarray(3).equals(bytes));
    if (data[2] !== 0 || data.length < 5 || data.length % 2 !== 1) return false;
    for (let i=3; i<data.length; i+=2)
        if (![0,1,3,4,7,8,0x4000,0x400a,0x400b,0x400c].includes(data.readUInt16LE(i))) return false;
    return true;
}
function check(condition, message = "Invalid managed coordinator frame") {
    if (!condition) throw Error(message);
}

class Ziggurat extends Adapter {
    pending = new Map();
    waiters = new Set();
    queue = new Queue(4);
    relayContext = new AsyncLocalStorage();
    controls = new Map();
    timeQueries = new Map();
    neighborTables = new Map();
    neighborPages = new Map();
    accessPoints = new Map();
    accessPointIds = new Set();
    nextId = 1;
    retired = new Set();
    zdoSeq = 0;
    ready = false;
    joining = false;

    constructor(network, transport, backupPath, options) {
        super(network, transport, backupPath, options);
        check(/^ws:\/\/127\.0\.0\.1:[1-9]\d{0,4}$/.test(transport.path) && new URL(transport.path).port,
            "Ziggurat requires a loopback WebSocket");
        check(network.networkKey?.length === 16 && network.networkKey.every(byte => byte === 0),
            "Use only the zero placeholder for the server-owned key");
        this.url = transport.path;
        const testWrites = process.env.ZIGGURAT_TEST_WRITES === "1";
        this.lighting = process.env.ZIGGURAT_LIGHTING === "1";
        if (this.lighting) check(process.env.ZIGGURAT_PILOT !== "1", "Conflicting lighting and pilot policies");
        this.pilot = this.lighting || process.env.ZIGGURAT_PILOT === "1";
        check(!process.env.ZIGGURAT_BENCH_TARGETS, "Conflicting policy: bench mode was retired");
        if (this.pilot) check(!testWrites, "Conflicting pilot policies");
        this.zcl = process.env.ZIGGURAT_ZCL === "1";
        if (this.zcl) check(!testWrites && !this.pilot, "Conflicting ZCL policies");
        this.readOnly = !testWrites && !this.zcl;
        this.expected = process.env.ZIGGURAT_EXPECTED_IEEE;
        check(/^0x[0-9a-f]{16}$/.test(this.expected), "Pin the expected coordinator IEEE");
    }

    async start() {
        check(!this.ws, "Create a fresh adapter after disconnect");
        const subscribe = this.listenerCount("fabricIngress") > 0;
        const ws = this.ws = new WebSocket(this.url, {maxPayload: AP_FRAME_BYTES, handshakeTimeout: 4000,
            headers: {...(subscribe && {"X-Fabric-Ingress":"1"}), ...(this.zcl && {"X-Fabric-ZCL":"1"})},
            perMessageDeflate: false, followRedirects: false});
        ws.once("upgrade", response=>{
            this.zclEnabled = this.zcl && response.headers["x-fabric-zcl"] === "1";
            this.ingressEnabled = subscribe && response.headers["x-fabric-ingress"] === "1";
        });
        const hello = this.watch(msg => msg.hello, 5000);
        ws.on("message", (buf, binary) => {
            try {
                check(binary && buf.length >= 3 && (buf.length <= 4096 || buf[0] === AP_LIST));
                this.receive(buf);
            } catch {
                this.fail();
            }
        });
        ws.on("error", () => this.fail());
        ws.on("close", () => this.fail());
        try {
            await hello.promise;
            check(!this.zcl || this.zclEnabled, "Coordinator did not enable ZIGGURAT_ZCL");
            const info = await this.request(0x7e);
            check(info.length === 21 && info[0] === 1, "Managed-info v1 required");
            const n = this.networkOptions;
            const panID = info.readUInt16LE(2);
            const ext = info.subarray(4, 12);
            this.identity = ieee(info.subarray(13));
            check(n.channelList.length === 1 && n.channelList[0] === info[1] &&
                (this.zcl ? info[1] >= 11 && info[1] <= 26 : info[1] === 25) &&
                panID === n.panID && ext.equals(Buffer.from(n.extendedPanID)) && this.expected === this.identity,
                "Managed PAN, channel or coordinator mismatch");
            const hw = await this.request(2);
            check(hw.length === 8 && ieee(hw) === this.identity, "Radio identity mismatch");
            const fw = await this.request(1);
            check(fw.length > 3 && fw[0] === 2 && fw.readUInt16LE(1) === fw.length - 3);
            this.version = {type: "Ziggurat", meta: {revision: fw.toString("utf8", 3), protocol: 2}};
            if (this.lighting || this.zcl) check(/^ziggurat\/[^;]+; POSIX-fabric; [^;]+$/.test(this.version.meta.revision),
                "Requires a Linux fabric coordinator");
            if (this.pilot || this.zcl) {
                await this.refreshAccessPoints();
                this.inventoryTimer = setInterval(() => {
                    this.refreshAccessPoints().catch(() => this.fail());
                },30000);
                this.inventoryTimer.unref();
            }
            this.params = {panID, extendedPanID: ieee(ext), channel: info[1], nwkUpdateID: info[12]};
            this.ready = true;
            return "resumed";
        } catch (err) {
            this.fail();
            throw err;
        }
    }

    fail() {
        clearInterval(this.inventoryTimer);
        const notify = this.ready;
        this.ready = false;
        if (this.ws && this.ws.readyState !== WebSocket.CLOSED) this.ws.terminate();
        const error = Error("Ziggurat disconnected");
        for (const job of this.pending.values()) job.finish(error);
        for (const w of this.waiters) w.finish(error);
        if (notify) this.emit("disconnected");
    }

    async stop() {
        try {
            if (this.ready && this.joining) await this.permitJoin(0);
        } finally {
            this.ready = false;
            clearInterval(this.inventoryTimer);
            const ws = this.ws;
            if (ws?.readyState === WebSocket.OPEN) {
                // Let the server process Close before the caller exits.
                // A silent peer must not hold up a service stop indefinitely.
                const closed = new Promise(resolve => ws.once("close", resolve));
                const timer = setTimeout(() => ws.terminate(), 1000);
                try {
                    ws.close(1000);
                    await closed;
                } finally {
                    clearTimeout(timer);
                }
            } else this.fail();
        }
    }

    async getCoordinatorIEEE() { return this.identity; }
    async getCoordinatorVersion() { return this.version; }
    async getNetworkParameters() { return {...this.params}; }
    async supportsBackup() { return false; }

    // Do not recycle a timed-out request ID on this connection.
    async request(cmd, body = Buffer.alloc(0), timeout = 5000, zclReply) {
        check(this.ws?.readyState === WebSocket.OPEN, "Ziggurat disconnected");
        check(body.length <= 4093, "Managed request too large");
        check(this.pending.size + this.retired.size < 0x3fff, "No free request IDs");
        let id;
        do {
            id = this.nextId;
            this.nextId = (id % 0x3fff) + 1;
        } while (this.pending.has(id) || this.retired.has(id));
        const frame = Buffer.alloc(3 + body.length);
        frame[0] = cmd;
        frame.writeUInt16LE(id << 2, 1);
        body.copy(frame, 3);
        const required = new Set([cmd]);
        if (cmd === 0x30) {
            required.add(0x11);
            if (body[0] & 2) required.add(0x12);
        }
        if (cmd === 0x31 || cmd === 0x32) required.add(0x13); // BroadcastConfirm, never an APS ACK
        return new Promise((resolve, reject) => {
            const expire = () => {
                // Only wait past the caller's deadline if the application
                // already answered and the APS verdict alone is outstanding.
                const remaining = job.apsUntil - performance.now();
                if (zclReply?.matched && required.size === 1 && required.has(0x12) && remaining > 0) {
                    timer = setTimeout(expire, Math.ceil(remaining));
                    return;
                }
                this.retired.add(id);
                const missing = [...required].map(c=>c===cmd ? "result" : c===0x11 ? "handoff" :
                    c===0x12 ? "aps" : "broadcast").join(",");
                const detail = zclReply?.matched ? " zcl=matched" : "";
                finish(Object.assign(Error(`Ziggurat request timed out missing=${missing}${detail}`),{code:"ETIMEDOUT"}));
            };
            let timer = setTimeout(expire, timeout);
            const finish = (err, value) => {
                clearTimeout(timer);
                this.pending.delete(id);
                if (err) reject(err);
                else resolve(value);
            };
            const job = {cmd, required, finish, zclReply, apsUntil:0};
            this.pending.set(id, job);
            try {
                this.ws.send(frame, err => { if (err) finish(err); });
            } catch (err) {
                finish(err);
            }
        });
    }

    receive(frame) {
        const cmd = frame[0], tag = frame.readUInt16LE(1), id = tag >> 2;
        const b = frame.subarray(3);
        if (!this.hello) {
            check(frame.equals(Buffer.from([0, 3, 0, 2, 1])));
            this.hello = true;
            this.dispatch({hello: true});
            return;
        }
        if (id) {
            const job = this.pending.get(id);
            if (!job) return;
            check(job.required.has(cmd) && (tag & 3) === (cmd === job.cmd ? 1 : 3) && b.length);
            if (b[0]) {
                const detail = (cmd === 0x12 && b[0] === 7 ? " (APS ACK timeout)" : "") +
                    (job.zclReply?.matched ? " zcl=matched" : "");
                return job.finish(Object.assign(Error("Ziggurat command " + cmd + " status " + b[0] + detail),
                    {command:cmd,status:b[0]}));
            }
            if (cmd === job.cmd) {
                if (cmd === 0x30) check(b.length === 2);
                if (cmd === 0x31 || cmd === 0x32) check(b.length === 1);
                job.result = b.subarray(1);
            } else check(b.length === 1);
            job.required.delete(cmd);
            if (cmd === 0x11 && job.required.has(0x12)) job.apsUntil = performance.now() + apsVerdictMs;
            if (!job.required.size) job.finish(null, job.result);
            return;
        }
        check(tag === 3 && cmd !== 0 && cmd !== 0x31 && cmd !== 0x32);
        if (!this.ready) return;
        if (cmd === 0x10) this.receivedAps(b);
        if (cmd === 0x15) {
            check(this.ingressEnabled && b.length === 31);
            const ap = ieee(b.subarray(0,8)), source = ieee(b.subarray(10,18));
            const kind = ["nwk","aps","report","read_response","default_response"][b[19]];
            const ms = Number(b.readBigUInt64LE(23));
            check(kind && ms <= 8640000000000000 && ap !== this.identity &&
                ap !== "0x0000000000000000" && ap !== "0xffffffffffffffff");
            this.emit("fabricIngress", {ap,address:b.readUInt16LE(8),
                source:source==="0x0000000000000000" ? null : source, sequence:b[18],
                kind, endpoint:b[20], clusterID:b.readUInt16LE(21), observedAt:ms ? new Date(ms).toISOString() : null});
        }
        if (cmd === 0x20) {
            check(b.length === 13 && b.readUInt16LE() > 0 && b.readUInt16LE() < 0xfff8);
            const device = {networkAddress: b.readUInt16LE(), ieeeAddr: ieee(b.subarray(2, 10))};
            this.forgetNeighbor(device);
            this.emit("labJoin", {...device, parent:b.readUInt16LE(10), type:(b[12]>>1)&3});
            this.emit("deviceJoined", device);
        }
        if (cmd === 0x21) {
            check(b.length === 22);
            const device = {networkAddress: b.readUInt16LE(),
                ...((b[2] & 1) ? {ieeeAddr: ieee(b.subarray(3, 11))} : {})};
            this.forgetNeighbor(device);
            this.emit("labLeave", {...device, reason:b[11], rejoin:!!(b[2]&2)});
            if (!(b[2] & 2)) this.emit("deviceLeave", device);
        }
    }

    watch(match, timeout, retryAfter) {
        const {promise, resolve, reject} = Promise.withResolvers();
        // Match Herdsman Waitress.remove: cancellation detaches, without
        // delivering a fictitious payload to an abandoned OTA promise.
        const cancel = () => {
            clearTimeout(timer);
            clearTimeout(early);
            this.waiters.delete(waiter);
        };
        const finish = (err, value) => {
            cancel();
            if (err) reject(err);
            else {
                result.matched = true;
                resolve(value);
            }
        };
        const waiter = {match, finish};
        const expire = () => {
            const r = result.trace;
            const detail = r ? ` ${r.operation} expected=${r.expected} delivery=${r.delivery} observed=${r.observed}` : "";
            const error = Error("Ziggurat reply timeout" + detail);
            finish(Object.assign(error,{code:"ETIMEDOUT"}));
        };
        const timer = setTimeout(expire, timeout);
        // Never shorten a pending send. Only a confirmed read with a missing
        // response may spend the rest of its budget on a new transaction.
        const early = retryAfter && retryAfter < timeout ? setTimeout(() => {
            if (result.trace?.delivery === "confirmed")
                finish(Object.assign(Error("Missing read response"), {retryReadMs:timeout-retryAfter}));
        },retryAfter) : undefined;
        this.waiters.add(waiter);
        const result = {promise, cancel};
        return result;
    }

    dispatch(msg) {
        for (const waiter of this.waiters) if (waiter.match(msg)) waiter.finish(null, msg);
    }

    forgetNeighbor(device) {
        for (const tables of [this.neighborTables,this.neighborPages]) {
            tables.delete(device.networkAddress);
            for (const {rows} of tables.values()) {
                for (const [id,row] of rows)
                    if (id === device.ieeeAddr || row.nwkAddress === device.networkAddress) rows.delete(id);
            }
        }
    }

    // Only a complete Mgmt_Lqi replaces the last display sample. If a page
    // times out, the next read starts from page zero. No local RF at address 0.
    recordNeighbors(address, page) {
        const now = performance.now();
        for (const [source,table] of this.neighborTables)
            if (now-table.at > tableLifetime) this.neighborTables.delete(source);
        for (const [source,table] of this.neighborPages)
            if (now-table.at > 30000) this.neighborPages.delete(source);
        if (!address || address >= 0xfff8) return;
        if (page.startIndex === 0)
            this.neighborPages.set(address,{at:now, rows:new Map(), count:0, total:page.neighborTableEntries, addresses:new Set()});
        const table = this.neighborPages.get(address);
        if (!table) return;
        if (table.count !== page.startIndex || table.total !== page.neighborTableEntries ||
            table.count+page.entryList.length>table.total || (!page.entryList.length && table.total))
            return this.neighborPages.delete(address);
        for (const row of page.entryList) {
            if (table.addresses.has(row.nwkAddress)) return this.neighborPages.delete(address);
            table.addresses.add(row.nwkAddress);
            table.count++;
            if (row.relationship === 4 || row.extendedPanId?.length !== 8 ||
                !this.networkOptions.extendedPanID.every((v,i)=>v===row.extendedPanId[i])) continue;
            table.rows.set(row.eui64,row);
        }
        if (table.count===table.total) {
            this.neighborTables.set(address,{at:table.at,rows:table.rows});
            this.neighborPages.delete(address);
        }
    }

    async refreshAccessPoints() {
        if (this.inventoryRequest) return this.inventoryRequest;
        this.inventoryRequest = this.request(AP_LIST).then(data => {
            check(data[0] === 1 && (data.length - 1) % 10 === 0, "Invalid AP inventory");
            const next = new Map();
            const seen = new Set([this.identity,"0x0000000000000000","0xffffffffffffffff"]);
            for (let i=1; i<data.length; i+=10) {
                const address = data.readUInt16LE(i);
                const id = ieee(data.subarray(i+2,i+10));
                check(address > 0 && address < 0xfff8 && !next.has(address) && !seen.has(id),
                    "Invalid AP identity or address");
                next.set(address,id);
                seen.add(id);
            }
            if (next.size !== this.accessPoints.size ||
                [...next].some(([nwk,id]) => this.accessPoints.get(nwk) !== id)) {
                // Table keys are short addresses and can be reused.
                this.neighborTables.clear();
                this.neighborPages.clear();
                this.accessPoints = next;
                this.accessPointIds = seen;
            }
            return this.accessPoints;
        }).finally(() => { this.inventoryRequest = undefined; });
        return this.inventoryRequest;
    }

    async pilotRouters(existing) {
        const inventory = await this.refreshAccessPoints();
        const routers = [];
        const usedAddresses = new Set(existing.map(n=>n.networkAddress));
        const usedIds = new Set(existing.map(n=>n.ieeeAddr));
        for (const [address,id] of inventory) {
            if (usedAddresses.has(address) || usedIds.has(id)) continue;
            routers.push(await this.pilotRouter(address,id));
        }
        check(inventory === await this.refreshAccessPoints(), "AP inventory changed during network scan");
        return routers;
    }

    async pilotRouter(address,id) {
        const node = {ieeeAddr:id, networkAddress:address, type:"Router",failed:[],
            friendlyName:"AP " + id + " · Ethernet",
            definition:{vendor:"Zigbee Fabric",model:"AP",description:"Ethernet router",supports:""}};
        let index=0, total;
        const rows=[];
        try {
            do {
                const [status,page]=await this.sendZdo(node.ieeeAddr,address,0x31,Buffer.from([0,index]),false);
                check(status===0 && page.startIndex===index && (page.entryList.length || !page.neighborTableEntries));
                total ??= page.neighborTableEntries;
                index+=page.entryList.length;
                check(index<=total && total===page.neighborTableEntries);
                rows.push(...page.entryList.filter(r=>this.networkOptions.extendedPanID.every((v,i)=>v===r.extendedPanId?.[i])));
            } while(index<total);
        } catch {
            node.failed.push("lqi");
            rows.length=0;
        }
        return {node,rows};
    }

    // A neighbor row is measured by the owner of the table. AP tables may
    // contain synthetic backbone values, so never use them to rank downlinks.
    pilotLinks(device, apNames={}, routerAt=()=>undefined) {
        const now = performance.now();
        const tableAt = address => {
            const t = this.neighborTables.get(address);
            if (t && now-t.at <= tableLifetime) return t;
        };
        const stale = t => !!t && now-t.at > freshTableAge;
        const time = t => t ? new Date(performance.timeOrigin+t.at).toISOString() : null;
        const label = nwk => apNames[this.accessPoints.get(nwk)] ?? "AP "+nwk.toString(16).padStart(4,"0");
        const reading = (table,id,nwk,type) => {
            const row = table?.rows.get(id);
            if (row?.nwkAddress === nwk && row.deviceType === type) return row;
        };
        const {ieeeAddr, networkAddress} = device;
        if (device.type === "Router") {
            const own = tableAt(networkAddress);
            const aps = [];
            let linkquality = null, peer = null;
            for (const [nwk,id] of this.accessPoints) {
                const ap = tableAt(nwk);
                const at_device = reading(own,id,nwk,1)?.lqi ?? null;
                const at_ap = reading(ap,ieeeAddr,networkAddress,1)?.lqi ?? null;
                aps.push({name:label(nwk),at_device,at_ap,ap_sampled_at:time(ap),ap_stale:stale(ap)});
                if (at_device !== null && (linkquality === null || at_device > linkquality)) linkquality = at_device;
            }
            if (own) for (const row of own.rows.values()) {
                if (row.deviceType !== 1 || !row.nwkAddress || row.nwkAddress === networkAddress ||
                    this.accessPoints.has(row.nwkAddress) || this.accessPointIds.has(row.eui64)) continue;
                const neighbor = routerAt(row.nwkAddress);
                if (neighbor && neighbor.ieeeAddr === row.eui64 && (!peer || row.lqi > peer.lqi))
                    peer = {name:neighbor.name, lqi:row.lqi};
            }
            return {linkquality:stale(own) ? null : linkquality,
                fabric_lqi:{aps,device_sampled_at:time(own),best_peer:peer,stale:stale(own)}};
        }
        const freshParents = [], oldParents = [];
        if (device.type === "EndDevice") for (const source of this.neighborTables.keys()) {
            const table = tableAt(source);
            const row = reading(table,ieeeAddr,networkAddress,2);
            if (row?.relationship !== 1) continue;
            const name = this.accessPoints.has(source) ? label(source) : routerAt(source)?.name;
            const parents = stale(table) ? oldParents : freshParents;
            parents.push({name:name ?? "0x"+source.toString(16).padStart(4,"0"),lqi:row.lqi,sampled_at:time(table)});
        }
        const parents = freshParents.length ? freshParents : oldParents;
        return {linkquality:freshParents.length===1 ? freshParents[0].lqi : null,
            fabric_lqi:{parents,stale:parents.length>0 && !freshParents.length}};
    }

    receivedAps(b) {
        check(b.length >= 17 && b.readUInt16LE(15) === b.length - 17);
        const address = b.readUInt16LE(), dst = b.readUInt16LE(2), profile = b.readUInt16LE(7);
        const clusterID = b.readUInt16LE(9), endpoint = b[11], destinationEndpoint = b[12];
        const data = b.subarray(17);
        if (profile === 0 && !endpoint && !destinationEndpoint) {
            if (!(clusterID & 0x8000) && clusterID !== 0x13) return;
            let response;
            try { response = Zdo.Buffalo.readResponse(true, clusterID, data); } catch { return; }
            if (dst === 0 && !(b[4] & 1)) {
                if ((this.pilot || this.zcl) && clusterID === 0x8031 && response[0] === 0)
                    this.recordNeighbors(address,response[1]);
                this.dispatch({address, zdo: clusterID, tsn: data[0], response});
            }
            this.emit("zdoResponse", clusterID, response);
        } else if ((profile === 0x104 || (this.zcl && applicationProfile(profile))) &&
            endpoint && (destinationEndpoint || (this.zcl && (b[4] & 1)))) {
            let header;
            try { header = Zcl.Header.fromBuffer(data); } catch { return; }
            if (!header) return;
            const msg = {address, clusterID, endpoint, destinationEndpoint, profileID:profile, header, data,
                linkquality: b[13], groupID: b[4] & 1 ? b.readUInt16LE(5) : 0, wasBroadcast: dst >= 0xfff8};
            if (dst === 0 && !(b[4] & 1)) {
                const control = clusterID === 6 && destinationEndpoint === 1 &&
                    this.controls.get(address + ":" + endpoint);
                // Only the two Time reads observed in the lab. Match the requesting
                // address, endpoint, sequence and attribute list on the way out.
                if (this.pilot && clusterID === 10 && address > 0 && address < 0xfff8 &&
                    destinationEndpoint === 1 && [0,16].includes(data[0]) && data[2] === 0) {
                    const attrs = data.subarray(3).toString("hex");
                    if (attrs === "00000200" || attrs === "0700") {
                        if (this.timeQueries.size >= 32) this.timeQueries.delete(this.timeQueries.keys().next().value);
                        this.timeQueries.set(address + ":" + endpoint, {seq:data[1], attrs, until:performance.now()+5000});
                    }
                }
                // Accept only standard unicast reports of the Boolean OnOff attribute.
                if (clusterID === 6 && destinationEndpoint === 1 && data.length === 7 &&
                    [8,24].includes(data[0]) && data[2] === 10 && data.readUInt16LE(3) === 0 &&
                    data[5] === 16 && data[6] <= 1) {
                    if (control?.sent) {
                        control.observed = {state:data[6] ? "ON":"OFF", at:performance.now()};
                        if (control.observed.state === control.command) control.report.resolve();
                    }
                }
                this.dispatch(msg);
                // The requester must receive its response. Do not republish old
                // cached state for a success ACK or a provisional contradictory
                // read. Reports and the final independent read always pass through.
                if (control?.sent && [8,24].includes(data[0])) {
                    if (data[1] === control.commandSeq && data[2] === 11 && data.length === 5 &&
                        data[3] === control.commandID && data[4] === 0) return;
                    if (data[1] === control.firstReadSeq && data[2] === 1 && data.length === 8 &&
                        data.readUInt32LE(3) === 0x10000000 && data[7] <= 1 &&
                        control.command !== "TOGGLE" && (data[7] ? "ON":"OFF") !== control.command) return;
                }
            }
            this.emit("zclPayload", msg);
        }
    }

    async permitJoin(seconds, target) {
        check(!this.readOnly || seconds === 0 || this.pilot, "Read-only session");
        check(!(this.pilot || this.zcl) || seconds <= 60, "Router join limited to 60 seconds");
        check(this.ready && target === undefined && Number.isInteger(seconds) && seconds >= 0 && seconds <= 254,
            "Only bounded router-only join windows supported");
        if (seconds) this.joining = true;
        const result = await this.request(0x34, Buffer.from([seconds, 0, 0]));
        check(!result.length);
        this.joining = seconds > 0;
    }

    // Release the queue while waiting for a report.
    // A newer click supersedes only the verification of this same relay.
    async pilotControl(endpoint, command, send) {
        check(this.pilot && this.ready, "Pilot unavailable");
        const key = endpoint.deviceNetworkAddress + ":" + endpoint.ID;
        const control = {command, report:Promise.withResolvers()};
        const current = () => this.controls.get(key) === control;
        this.controls.set(key, control);
        const start = performance.now();
        try {
            await this.relayContext.run(control, send);
            const elapsed = () => Math.round(performance.now() - start);
            const timing = {command_ms:elapsed(), queue_ms:control.queueMs ?? "unknown"};
            if (current() && control.sent && command !== "TOGGLE" && !control.observed)
                await Promise.race([control.report.promise, delay(200)]);
            if (!current()) return {...timing, superseded:true};
            const report = control.observed;
            if (report?.state === command && endpoint.deviceNetworkAddress === control.nwk)
                return {...timing, report_ms:Math.round(report.at - start), state:report.state};
            // Toggle has no predicted state. Missing or conflicting reports also need a read.
            const read = async timeout => {
                const {onOff} = await endpoint.read("genOnOff", ["onOff"], {timeout});
                check([0,1,false,true].includes(onOff), "No relay state in readback");
                return onOff ? "ON" : "OFF";
            };
            // Split the normal 10 s read budget only for always-on routers.
            // A new Endpoint.read allocates a fresh ZCL transaction number.
            control.routerRead = endpoint.getDevice()?.type === "Router";
            let state;
            try {
                state = await this.relayContext.run(control, read, 10000);
            } catch (error) {
                if (!error.retryReadMs) throw error;
                if (!current()) return {...timing, superseded:true};
                if (endpoint.deviceNetworkAddress !== control.nwk) throw error;
                timing.read_retry = 1;
                state = await read(error.retryReadMs);
            }
            if (!timing.read_retry && current() && command !== "TOGGLE" && state !== command) {
                // A light can still be fading. Never resend an actuation.
                timing.first_state = state;
                timing.first_read_ms = elapsed();
                await delay(1000);
                if (current()) state = await read(10000);
            }
            if (!current()) return {...timing, superseded:true};
            return {...timing, readback_ms:elapsed(), state};
        } finally {
            if (current()) this.controls.delete(key);
        }
    }

    consumeTimeReply(nwk, endpoint, data) {
        const key = nwk + ":" + endpoint;
        const q = this.timeQueries.get(key);
        if (!q || q.until < performance.now() || data[0] !== 24 || data[1] !== q.seq || data[2] !== 1)
            return false;
        const valid = q.attrs === "0700"
            ? data.length === 11 && data.readUInt32LE(3) === 0x23000007
            : data.length === 19 && data.readUInt32LE(3) === 0xe2000000 &&
                data.readUInt32LE(11) === 0x2b000002 && Math.abs(data.readInt32LE(15)) <= 86400;
        if (valid) this.timeQueries.delete(key);
        return valid;
    }

    checkRestricted(nwk, cluster, src, dst, data, waiter, ieeeAddr) {
        // Standard HA On/Off commands have no payload or manufacturer code.
        const pilotDevice = this.pilot && nwk > 0 && !this.accessPoints.has(nwk) && deviceId(ieeeAddr) &&
            (!this.lighting || !this.accessPointIds.has(ieeeAddr)) && ieeeAddr !== this.identity;
        const pilotEndpoint = pilotDevice && src === 1 && applicationEndpoint(dst);
        const relay = pilotEndpoint &&
            cluster === 6 && data.length === 3 && [1,17].includes(data[0]) && data[2] <= 2;
        // Same source device, unicast to this Trust Center EP1 only.
        const bind = pilotDevice && waiter && src === 0 && dst === 0 &&
            (cluster === 0x21 || (this.lighting && cluster === 0x22)) &&
            data.length === 22 && ieee(data.subarray(1,9)) === ieeeAddr && data[9] >= 1 && data[9] <= 240 &&
            data[12] === 3 && ieee(data.subarray(13,21)) === this.identity && data[21] === 1 &&
            ((this.lighting ? [6,8,0x300] : [6,8]).includes(data.readUInt16LE(10)) ||
                (cluster === 0x21 && data[9] === 1 && zbeaconMeter(ieeeAddr,nwk,data.readUInt16LE(10))));
        const meter = pilotEndpoint && waiter && dst === 1 && data[0] === 16 &&
            ((data[2] === 6 && meterReports.get(cluster)?.includes(data.subarray(3).toString("hex"))) ||
                (cluster === 0xb04 && data.length === 5 && data[2] === 0 &&
                    [0x600,0x601,0x604,0x605].includes(data.readUInt16LE(3)))) &&
            zbeaconMeter(ieeeAddr,nwk,cluster);
        const reporting = pilotEndpoint && waiter && [0,16].includes(data[0]) && data[2] === 6 &&
            ((cluster === 6 && data.subarray(3).equals(onOffReporting)) ||
             (cluster === 8 && data.subarray(3).equals(levelReporting)));
        const readLevel = pilotEndpoint && cluster === 8 && [0,16].includes(data[0]) &&
            data.length === 5 && data[2] === 0 && data.readUInt16LE(3) === 0;
        const timeReply = this.pilot && cluster === 10 && src === 1 && this.consumeTimeReply(nwk,dst,data);
        const light = this.lighting && pilotEndpoint && lightingRequest(cluster,data,waiter);
        if (!relay && !timeReply && !bind && !meter && !reporting && !readLevel && !light) {
            if (src === 0) {
                check([2,4,5,0x31].includes(cluster) || (cluster===0x32 && data.length===2), "Read-only session");
            } else {
                const h = Zcl.Header.fromBuffer(data);
                check([0,6].includes(cluster) && h?.isGlobal && !h.frameControl.direction &&
                    h.commandIdentifier === 0 && !h.frameControl.manufacturerSpecific &&
                    data.length >= 5 && data.length % 2 === 1, "Read-only session");
            }
        }
        return {relay,light};
    }

    // Keep ZDO (endpoint zero) out of the generic application command path.
    checkDevice(nwk, id) {
        check(nwk > 0 && !this.accessPoints.has(nwk) && deviceId(id) &&
            id !== this.identity && !this.accessPointIds.has(id), "Invalid device target");
    }

    checkZdo(nwk, id, cluster, data) {
        if (zdoReads.has(cluster)) return;
        this.checkDevice(nwk,id);
        check(ieee(data.subarray(1,9)) === id, "Mismatched ZDO source");
        if (cluster === 0x34) {
            check(data.length === 10 && [0,128].includes(data[9]), "Invalid device leave");
            return;
        }
        check([0x21,0x22].includes(cluster) && applicationEndpoint(data[9]), "Invalid binding");
        if (data[12] === 1) {
            check(data.length === 15 && groupId(data.readUInt16LE(13)), "Invalid group binding");
        } else {
            const target = ieee(data.subarray(13,21));
            check(data[12] === 3 && data.length === 22 && applicationEndpoint(data[21]) &&
                deviceId(target) && (target === this.identity || !this.accessPointIds.has(target)), "Invalid binding target");
        }
    }

    async unicast(nwk, cluster, src, dst, data, timeout, waiter, ieeeAddr, profile = src ? 0x104 : 0) {
        try {
            check(this.ready && Number.isInteger(nwk) && nwk >= 0 && nwk < 0xfff8, "Unicast unavailable");

            if (this.zcl) {
                if (src === 0) {
                    check(profile === 0 && dst === 0, "Invalid ZDO endpoint");
                    this.checkZdo(nwk,ieeeAddr,cluster,data);
                } else {
                    this.checkDevice(nwk,ieeeAddr);
                    check(applicationEndpoint(dst), "Invalid destination endpoint");
                    checkZcl(profile,src,cluster,data);
                }
            } else check(profile === (src ? 0x104 : 0), "Unsupported profile");

            const {relay,light} = this.readOnly
                ? this.checkRestricted(nwk,cluster,src,dst,data,waiter,ieeeAddr) : {};
            const body = Buffer.alloc(23 + data.length);
            // Stack-selected routing, fresh APS sequence. Use extended ACK timeout
            // for HA devices, including sleepy devices after a client restart.
            body[0] = src ? 10 : 0;
            body.writeUInt16LE(nwk, 1);
            body.writeUInt16LE(profile, 11);
            body.writeUInt16LE(cluster, 13);
            body[15] = src;
            body[16] = dst;
            body[18] = 30;
            body.writeUInt16LE(data.length, 21);
            data.copy(body, 23);
            const control = this.relayContext.getStore();
            if (control && this.controls.get(nwk + ":" + dst) === control) {
                if (relay) {
                    control.nwk = nwk;
                    control.sent = true;
                    control.commandSeq = data[1];
                    control.commandID = data[2];
                    control.observed = undefined;
                } else if (cluster === 6 && src === 1 && data[2] === 0) {
                    control.firstReadSeq = data[1];
                }
            }
            // A solicited Time read response has no ZCL response waiter.
            // The pinned stack allows 5 s + 7.68 s after handoff for an
            // indirect APS ACK. Let it report a verdict, including failure.
            const timeResponse = profile===0x104 && cluster===10 && src && !waiter &&
                data[0]===0x18 && data[2]===1;
            const delivery = this.request(0x30, body, timeResponse ? Math.max(timeout,apsVerdictMs) : timeout,
                src ? waiter : undefined);
            const [, reply] = await Promise.all([delivery.then(() => {
                if (waiter?.trace) waiter.trace.delivery = "confirmed";
            }), waiter?.promise]);
            if (reply?.header?.isGlobal && reply.header.commandIdentifier === 11 && reply.data.at(-1)) {
                throw Object.assign(Error("ZCL Default Response status " + reply.data.at(-1)), {
                    defaultResponseStatus:reply.data.at(-1),
                });
            }
            // Groups Add/Remove responses carry the requested group ID.
            if (cluster === 4 && (light || (this.zcl && src && waiter && [1,17].includes(data[0]) &&
                [0,3,5].includes(data[2])))) {
                check(reply?.data.length === 6 && reply.data.readUInt16LE(4) === data.readUInt16LE(3),
                    "Unexpected Groups response");
            }
            return reply;
        } finally {
            waiter?.cancel();
        }
    }

    // Both sends have a terminal broadcast verdict and no per-device ACK.
    // A group has no APS destination endpoint on the wire.
    async #sendMany(id, profile, cluster, src, dst, data) {
        const group = dst === undefined;
        const offset = group ? 8 : 9;
        const body = Buffer.alloc(offset + 5 + data.length);
        body.writeUInt16LE(id,1);
        body.writeUInt16LE(profile,3);
        body.writeUInt16LE(cluster,5);
        body[7] = src;
        if (!group) body[8] = dst;
        body[offset+1] = 30;
        body.writeUInt16LE(data.length,offset+3);
        data.copy(body,offset+5);
        await this.request(group ? 0x32 : 0x31,body);
    }

    async sendZclFrameToGroup(id, frame, src = 1, profile = 0x104) {
        check((this.lighting || this.zcl) && this.ready && groupId(id), "Unsupported managed group");
        const data = frame.toBuffer();
        if (this.zcl) checkZcl(profile,src,frame.cluster.ID,data);
        else check(src === 1 && profile === 0x104 && data[0] === 17 && lightCommand(frame.cluster.ID,data),
            "Unsupported lighting group command");
        await this.queue.execute(()=>this.#sendMany(id,profile,frame.cluster.ID,src,undefined,data), "group:" + id);
    }

    async sendZclFrameToAll(endpoint, frame, src, destination, profile = 0x104) {
        check(this.zcl && this.ready && broadcastAddress(destination) &&
            (applicationEndpoint(endpoint) || endpoint === 255), "Unsupported managed broadcast");
        const data = frame.toBuffer();
        checkZcl(profile,src,frame.cluster.ID,data);
        await this.queue.execute(()=>this.#sendMany(destination,profile,frame.cluster.ID,src,endpoint,data), "broadcast");
    }

    sendZdo(ieeeAddr, nwk, cluster, payload, disableResponse) {
        return this.queue.execute(async () => {
            // Permit and channel changes belong to the managed coordinator.
            check(zdoReads.has(cluster) || cluster === 0x21 || cluster === 0x22 || (this.zcl && cluster === 0x34),
                "Unsupported managed ZDO command");
            const response = Zdo.Utils.getResponseClusterId(cluster);
            check(payload.length && (disableResponse || response !== undefined), "Invalid ZDO request");
            const data = Buffer.from(payload);
            data[0] = this.zdoSeq = (this.zdoSeq + 1) & 0xff;
            if (this.zcl && nwk === 0xfffd) {
                check(this.ready && disableResponse && cluster === 0 && data.length === 11 &&
                    deviceId(ieeeAddr) && ieee(data.subarray(1,9)) === ieeeAddr &&
                    data.readUInt16LE(9) === 0, "Invalid network address lookup");
                return this.#sendMany(nwk,0,cluster,0,0,data);
            }
            const waiter = disableResponse ? undefined : this.watch(m => {
                if (m.address !== nwk || m.zdo !== response || m.tsn !== data[0]) return false;
                if (m.response[0] !== 0 || ![2,4,5].includes(cluster)) return true;
                const descriptor = m.response[1];
                return descriptor?.nwkAddress === nwk && (cluster !== 4 || descriptor.endpoint === data[3]);
            }, 10000);
            return (await this.unicast(nwk, cluster, 0, 0, data, 10000, waiter, ieeeAddr))?.response;
        }, nwk);
    }

    waitFor(address, endpoint, frameType, direction, tsn, clusterId, commandId, defaultRspCommandId, timeout, localEp, request) {
        const matcher = {address, endpoint, frameType, clusterId, commandId, defaultRspCommandId, transactionSequenceNumber: tsn};
        const onOffRead = frameType === 0 && clusterId === 6 && commandId === 1 && defaultRspCommandId === 0;
        const retryAfter = onOffRead && this.relayContext.getStore()?.routerRead ? 3000 : undefined;
        const waiter = this.watch(m => {
            if (!m.header) return false;
            const fc = m.header.frameControl;
            if (request && (request.profile !== m.profileID ||
                request.manufacturerCode !== m.header.manufacturerCode)) return false;
            const isDefault = fc.frameType === 0 && m.header.commandIdentifier === 11;
            if (waiter.trace && m.address === address && m.clusterID === clusterId) {
                // Keep headers only. A successful Default Response cannot
                // establish that the requested reporting record was installed.
                const observed = `cmd=${m.header.commandIdentifier},dir=${fc.direction},tsn=${m.header.transactionSequenceNumber},ep=${m.endpoint}->${m.destinationEndpoint}`;
                const status = isDefault && m.data.length === m.header.length + 2
                    ? `,for=${m.data.at(-2)},status=${m.data.at(-1)}` : "";
                waiter.trace.observed = observed + status;
            }
            if (localEp !== undefined && localEp !== m.destinationEndpoint) return false;
            if (isDefault && (m.data.length !== m.header.length + 2 ||
                (defaultRspCommandId !== undefined && m.data.at(-2) !== defaultRspCommandId))) return false;
            if (isDefault && (frameType !== 0 || commandId !== 11) && m.data.at(-1) === 0) return false;
            return fc.direction === direction && Adapter.zclWaitressValidator(m, matcher);
        }, timeout, retryAfter);
        const configure = frameType === 0 && commandId === 7 && defaultRspCommandId === 6;
        if (configure || onOffRead)
            waiter.trace = {operation:configure ? "configReport" : "onOffRead",
                expected:`cmd=${commandId},dir=${direction},tsn=${tsn},ep=${endpoint}->${localEp}`,
                delivery:"pending", observed:"none"};
        return waiter;
    }

    sendZclFrameToEndpoint(ieeeAddr, nwk, endpoint, frame, timeout, disableResponse, _recovery, src = 1, profile = 0x104) {
        const control = this.relayContext.getStore();
        const queued = control && performance.now();
        // Pilot switches have independently addressed relays. Serialize OnOff
        // commands and reads together per endpoint. Lighting converters may
        // combine OnOff and Level, so keep their device-wide ordering.
        const key = this.pilot && !this.lighting && frame.cluster.ID === 6 ? nwk + ":" + endpoint : nwk;
        return this.queue.execute(async () => {
            if (control && frame.header.frameControl.frameType === 1)
                control.queueMs = Math.round(performance.now() - queued);
            check(applicationEndpoint(endpoint) && (this.zcl ? applicationEndpoint(src) && applicationProfile(profile) :
                profile === 0x104 && src === 1), "Unsupported endpoint/profile");
            const h = frame.header, fc = h.frameControl;
            const data = frame.toBuffer();
            const explicit = !disableResponse && frame.command.response !== undefined;
            const response = explicit ? frame.command.response :
                fc.disableDefaultResponse ? undefined : 11;
            const waiter = response === undefined ? undefined : this.waitFor(nwk, endpoint,
                explicit ? fc.frameType : 0, 1 - fc.direction, h.transactionSequenceNumber,
                frame.cluster.ID, response, h.commandIdentifier, timeout, src,
                this.zcl ? {profile, manufacturerCode:h.manufacturerCode} : undefined);
            return this.unicast(nwk, frame.cluster.ID, src, endpoint, data, timeout, waiter, ieeeAddr, profile);
        }, key);
    }
}

for (const method of ["reset", "backup", "addInstallCode",
    "setChannelInterPAN", "sendZclFrameInterPANToIeeeAddr", "sendZclFrameInterPANBroadcast", "restoreChannelInterPAN"]) {
    Ziggurat.prototype[method] = async () => { throw Error("Unsupported managed operation: " + method); };
}
module.exports = Ziggurat;
