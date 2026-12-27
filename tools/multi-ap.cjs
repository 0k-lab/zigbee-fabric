// Isolated Linux integration. Only synthetic APs and disposable state.
"use strict";
const assert = require("node:assert/strict");
const fs = require("node:fs");
const {spawn, spawnSync, execFileSync} = require("node:child_process");
const {once} = require("node:events");
const {monitorEventLoopDelay} = require("node:perf_hooks");
const {setTimeout: sleep} = require("node:timers/promises");
const dgram = require("node:dgram");
const net = require("node:net");
const crypto = require("node:crypto");
const Adapter = require("./node_modules/zigbee-herdsman/dist/adapter/ziggurat.cjs");
const count = Number(process.argv[2]);
const devices = Number(process.argv[3] ?? 0);
const rounds = Number(process.argv[4] ?? 1);
const standalone = process.argv[5] === "--standalone";
assert(Number.isInteger(rounds) && rounds >= 1 && rounds <= 127 && (devices || rounds === 1));
const base = 0x3140;
assert(Number.isInteger(count) && base + count < 0xfff8);
assert(standalone ? count >= 2 && devices > 0 : count >= 3 || (count === 1 && !devices));
assert(Number.isInteger(devices) && devices >= 0 && devices * count <= base,
    "Use distinct synthetic device addresses below the AP range");
const root = fs.mkdtempSync("/tmp/test-");
const dir = root+"/path1";
let pin = "0200000000000abc";
const url = "ws://127.0.0.1:9999";
const bin = standalone ? "/srv/fabric-coordinator" : "/srv/ziggurat";
const port = 19790;
const args = standalone ? ["serve",dir,String(port),"9999"] :
    ["--fabric",dir,"--coordinator-eui",pin,"--zloe-security","psk","--zloe-port",String(port),
    "--listen","127.0.0.1:9999","--log-level","info"];
const aps = [];
const read = name => fs.readFileSync(dir+"/"+name);
let ext, server, client, network, logs = "";
const le = text => Buffer.from(text,"hex").reverse();
const hex = n => n.toString(16).padStart(4,"0");

async function provision(i,mixed) {
    const id = "020000000001" + hex(i);
    const nwk = base + i;
    const output = mixed ?? dir+"/"+id;
    let key;
    if (standalone) {
        // Same synthetic, unused ZLS2 session as coordinator/src/tests.rs.
        fs.mkdirSync(output,{mode:0o700});
        key = crypto.randomBytes(32);
        const state = Buffer.concat([key, Buffer.alloc(32)]);
        state.writeBigUInt64BE(BigInt(i),32);
        fs.writeFileSync(output+"/linux.state",state,{mode:0o600,flag:"wx"});
    } else {
        execFileSync("/srv/zloe-provision",[...(mixed ? [] : ["--fabric",dir]),"--output",output,
            "--coordinator-eui",pin,"--coordinator-ip",mixed ? "10.0.0.1" : "127.0.0.1","--channel","25",
            "--router-eui",id,"--router-nwk",hex(nwk)]);
        key = fs.readFileSync(output+"/backbone.key");
    }
    const socket = dgram.createSocket("udp4");
    socket.bind(0,"127.0.0.1");
    await once(socket,"listening");
    if (standalone) args.push(id,hex(nwk),String(socket.address().port),output+"/linux.state");
    const ap = {id,nwk,socket,key,row:id+" 127.0.0.1:"+socket.address().port+"\n",acks:new Map(),ackCount:0,tx:0};
    if (!standalone && i === 1) ap.firstState = fs.readFileSync(output+"/linux.state");
    socket.on("message", wire => {
        const aad = wire.subarray(0,23);
        assert.equal(aad.subarray(0,5).toString(),"ZLS2\x02");
        const parser = cipher(ap,aad,false);
        parser.setAuthTag(wire.subarray(-16));
        const msg = Buffer.concat([parser.update(wire.subarray(23,-16)),parser.final()]);
        if (mixed) assert(aad.readBigUInt64BE(13)>4096n,"Old ZLS2 transmit lease reused");
        assert(msg.subarray(9,17).equals(le(pin)));
        assert(msg.subarray(19,27).equals(ext));
        if (msg[3] === 1) {
            const seq = msg.readUInt32LE(5);
            ap.ackCount++;
            if (!ap.acks.has(seq)) ap.acks.set(seq, performance.now());
            if (ap.waiting?.seq === seq) ap.waiting.resolve();
        }
    });
    aps.push(ap);
}
function cipher(ap,aad,encrypt) {
    const secret = crypto.createHmac("sha256",ap.key).update(aad.subarray(0,13)).digest();
    const nonce = Buffer.concat([Buffer.alloc(4),aad.subarray(13,21)]);
    const create = encrypt ? crypto.createCipheriv : crypto.createDecipheriv;
    return create("aes-256-gcm",secret,nonce).setAAD(aad);
}
function packet(ap,as,frame,seq=ap.tx+1) {
    const data = Buffer.alloc(27 + (frame?.length ?? 0));
    data.write("ZL\x02");
    data[3] = frame ? 0 : 4; // Data or probe
    data[4] = 1;
    data.writeUInt32LE(seq,5);
    le(as.id).copy(data,9);
    data.writeUInt16LE(as.nwk,17);
    ext.copy(data,19);
    frame?.copy(data,27);
    const aad = Buffer.alloc(23);
    aad.write("ZLS2\x02");
    aad.writeBigUInt64BE(0x8000000000000000n + BigInt(ap.nwk),5);
    aad.writeBigUInt64BE(BigInt(++ap.tx),13);
    aad.writeUInt16BE(data.length,21);
    const enc = cipher(ap,aad,true);
    return Buffer.concat([aad,enc.update(data),enc.final(),enc.getAuthTag()]);
}
const probe = (ap, as=ap) => packet(ap,as);
const send = (ap,wire) => ap.socket.send(wire,port,"127.0.0.1");
async function until(check,label,attempts=100) {
    for (let i=0;i<attempts;i++) {
        if (await check()) return;
        await sleep(50);
    }
    throw Error("Timed out: "+label);
}
async function ping(ap) {
    const msg = probe(ap);
    send(ap,msg);
    await until(()=>ap.acks.has(ap.tx),"ZLS2 ACK");
    return msg;
}
async function denied(ap,wire) {
    const before = ap.ackCount;
    send(ap,wire);
    await sleep(200);
    assert.equal(ap.ackCount,before);
}

// Simulate an AP forwarding a report. The device supplies the NWK source,
// while the relay supplies the MAC source and NWK security counter.
function report(key,ap,address,tsn,zcl) {
    const mac = Buffer.from([0x61,0x88,ap.tx+1,0,0,0,0,0,0]);
    mac.writeUInt16LE(network.panID,3);
    mac.writeUInt16LE(ap.nwk,7);
    const nwk = Buffer.alloc(22);
    nwk.writeUInt16LE(0x0208); // Secured data to coordinator 0
    nwk.writeUInt16LE(address,4);
    nwk[6] = 15;
    nwk[7] = tsn;
    nwk[8] = 0x2d; // Network key, extended nonce, encryption and MIC-32
    nwk.writeUInt32LE(ap.tx+1,9);
    le(ap.id).copy(nwk,13);
    const nonce = Buffer.concat([nwk.subarray(13,21),nwk.subarray(9,13),nwk.subarray(8,9)]);
    const payload = Buffer.concat([Buffer.from([0,1,6,0,4,1,1,tsn]),zcl]);
    const ccm = crypto.createCipheriv("aes-128-ccm",key,nonce,{authTagLength:4});
    ccm.setAAD(nwk,{plaintextLength:payload.length});
    const encrypted = Buffer.concat([ccm.update(payload),ccm.final(),ccm.getAuthTag()]);
    nwk[8] = 0x28; // Security level is zero on the wire (NwkFrame::serialize).
    return Buffer.concat([mac,nwk,encrypted]);
}

function latency(times) {
    times.sort((a,b)=>a-b);
    const p = q => times.length ? +times[Math.ceil(q*times.length)-1].toFixed(2) : null;
    return {p50_ms:p(0.5),p95_ms:p(0.95),max_ms:p(1)};
}
const udp = table => table.split("\n").map(row=>row.trim().split(/\s+/))
    .find(fields=>fields[1]===(standalone?"0100007F:":"00000000:")+hex(port).toUpperCase());

// Compete for durable writes on the same disposable volume. Bound the file to
// one page. The sampled Linux socket backlog excludes user-space queues.
async function withPressure(work) {
    if (process.env.ZIGGURAT_TEST_PRESSURE!=="1") return work();
    const group = file=>fs.readFileSync("/sys/fs/cgroup/"+file,"utf8").trim();
    const throttled = ()=>Number(group("cpu.stat").match(/^nr_throttled (\d+)/m)[1]);
    const before=throttled();
    const file=await fs.promises.open(root+"/load","wx",0o600);
    const loop=monitorEventLoopDelay({resolution:5});
    const page=Buffer.alloc(4096), times=[], syncs=[];
    let done=false, peak=0;
    async function writer() {
        try {
            while (!done) {
                page.writeUInt32LE(times.length);
                const start=performance.now();
                const {bytesWritten}=await file.write(page,0,page.length,0);
                assert.equal(bytesWritten,page.length);
                const written=performance.now();
                await file.sync();
                const end=performance.now();
                times.push(end-start);
                syncs.push(end-written);
                const socket=udp(await fs.promises.readFile("/proc/net/udp","utf8"));
                peak=Math.max(peak,parseInt(socket[4].split(":")[1],16));
                await sleep(5);
            }
        } finally { await file.close(); }
    }
    loop.enable();
    await Promise.all([writer(),work().finally(()=>{done=true;})]).finally(()=>{
        loop.disable();
        console.log("Pressure",JSON.stringify({writes:times.length,write_sync:latency(times),
            sync_wait:latency(syncs),loop_p95_ms:loop.percentile(95)/1e6,loop_max_ms:loop.max/1e6,
            sampled_rx_peak_bytes:peak,throttled_periods:throttled()-before,
            cpu_max:group("cpu.max"),memory_limit:Number(group("memory.max")),
            memory_peak:Number(group("memory.peak"))}));
    });
}

async function load(key,tsn,pressure) {
    const drops = () => Number(udp(fs.readFileSync("/proc/net/udp","utf8")).at(-1));
    const before = drops();
    const healthy = pressure ? aps.slice(1) : aps;
    const reports = new Map();
    const hot = aps[0];
    const burst = pressure ? Array.from({length:128},()=>probe(hot)) : [];
    const first = hot.tx - burst.length + 1;
    function observe(msg) {
        const item = reports.get(msg.address);
        assert(item && !item.arrival && msg.clusterID === 6 && msg.endpoint === 1 &&
            msg.destinationEndpoint === 1 && item.zcl.equals(msg.data), "Unexpected ZCL report");
        item.arrival = performance.now();
    }
    client.on("zclPayload",observe);
    const start = performance.now();
    for (const wire of burst) send(hot,wire);
    // Model ziggurat-zloe-core unicast. APs run concurrently, each waiting for
    // its current ACK. Retry the same sequence and frame with a fresh nonce.
    let retries = 0;
    let timeouts = 0;
    await Promise.all(healthy.map(async ap=>{
        for (let i=0;i<devices;i++) {
            const address = i * count + ap.nwk - base;
            const zcl = Buffer.from([0x18,tsn,10,0,0,16,(address+tsn)&1]); // OnOff report
            const frame = report(key,ap,address,tsn,zcl);
            const seq = ap.tx+1;
            reports.set(address,{ap,seq,zcl,sent:performance.now()});
            for (let attempt=0;attempt<3 && !ap.acks.has(seq);attempt++) {
                if (attempt) retries++;
                const {resolve,promise} = Promise.withResolvers();
                ap.waiting = {seq,resolve};
                send(ap,packet(ap,ap,frame,seq));
                const timer = setTimeout(resolve,50);
                await promise;
                clearTimeout(timer);
                ap.waiting = undefined;
            }
            if (!ap.acks.has(seq)) timeouts++;
        }
    }));
    // Keep observing for late or duplicate reports. Record actual arrival times.
    await sleep(500);
    const items = [...reports.values()];
    const acked = items.filter(r=>r.ap.acks.has(r.seq));
    const delivered = items.filter(r=>r.arrival);
    const elapsed = Math.max(...delivered.map(r=>r.arrival))-start;
    console.log("Synthetic Zigbee load",JSON.stringify({
        tsn,reporting_aps:healthy.length, reports:items.length, missing:items.length-delivered.length,
        retries,timeouts,
        coordinator_udp_drops:drops()-before,
        coordinator_peak_kib:Number(fs.readFileSync("/proc/"+server.pid+"/status","utf8")
            .match(/^VmHWM:\s+(\d+)/m)[1]),
        reports_per_s:delivered.length ? Math.round(delivered.length*1000/elapsed) : 0,
        adapter:latency(delivered.map(r=>r.arrival-r.sent)),
        missing_acks:items.length-acked.length,
        // Timers can fire late under CPU pressure. Count wall-clock outliers
        // independently of whether the third timer actually expired.
        acks_over_150_ms:acked.filter(r=>r.ap.acks.get(r.seq)-r.sent>150).length,
        transport:latency(acked.map(r=>r.ap.acks.get(r.seq)-r.sent)),
        burst:burst.length, burst_acks:burst.filter((_,i)=>hot.acks.has(first+i)).length
    }));
    // Preserve the failed verdict above even if the coordinator catches up.
    if (delivered.length < items.length || acked.length < items.length) {
        await sleep(2000);
        console.log("Late arrivals",JSON.stringify({tsn,extra_ms:2000,
            reports:items.filter(r=>r.arrival).length-delivered.length,
            acks:items.filter(r=>r.ap.acks.has(r.seq)).length-acked.length}));
    }
    client.off("zclPayload",observe);
    assert(client.ready,"Adapter disconnected during load");
    assert.equal(delivered.length,items.length,"Missing ZCL reports from healthy APs");
    assert.equal(acked.length,items.length,"Missing transport ACKs from healthy APs");
    assert.equal(timeouts,0,"Transport retry budget exhausted by healthy APs");
    if (pressure) await ping(hot);
}
function publish(peers) {
    fs.writeFileSync(dir+"/next","v1\n"+peers.map(a=>a.row).join(""),{mode:0o600, flag:"wx"});
    fs.renameSync(dir+"/next",dir+"/aps.txt");
}
async function inventory(peers) {
    await until(async()=>{
        const seen = await client.refreshAccessPoints();
        return seen.size === peers.length && peers.every(p=>seen.get(p.nwk)==="0x"+p.id);
    },"AP registry");
}
async function start() {
    logs = "";
    server = spawn(bin,args);
    for (const stream of [server.stdout,server.stderr]) stream.on("data",b=>{logs=(logs+b).slice(-2400);});
    await until(()=>{
        assert.equal(server.exitCode,null,logs);
        // Per-peer diagnostics can evict the readiness line at large N.
        return new Promise(resolve=>{
            const socket = net.connect(9999,"127.0.0.1");
            socket.once("connect",()=>{socket.destroy(); resolve(true);});
            socket.once("error",()=>resolve(false));
        });
    },"managed startup",standalone ? 400 : 100); // Allow the APS duplicate cache to expire.
    client = new Adapter(network,{path:url,adapter:"ziggurat"},null,{});
    assert.equal(await client.start(),"resumed");
    assert.equal(await client.getCoordinatorIEEE(),"0x"+pin);
    await assert.rejects(client.request(0x7d,Buffer.of(1)), /[Mm]alformed|[Ss]tatus|request|rejected/i);
    for (const cmd of [0x20,0x21,0x03]) await assert.rejects(client.request(cmd));
    assert(client.ready);
}
async function stop() {
    await client.stop();
    const exit = once(server,"exit");
    server.kill("SIGKILL");
    await exit;
}
function rejectStart(argv,reason) {
    const bad = spawnSync(bin,argv,{timeout:3500,killSignal:"SIGKILL",encoding:"utf8"});
    assert(bad.status>0 && reason.test(bad.stderr+bad.stdout),"expected rejection: "+reason);
}
function configureClient(config) {
    const conf = Object.fromEntries(config.toString().trim().split("\n").map(row=>row.split("=")));
    setNetwork(parseInt(conf.pan,16),le(conf.epid));
    return Buffer.from(conf.key,"hex");
}
function setNetwork(panID,extended) {
    ext = extended;
    network = {panID,extendedPanID:[...ext],networkKey:Array(16).fill(0),channelList:[25]};
    Object.assign(process.env,{ZIGGURAT_LIGHTING:"1",ZIGGURAT_EXPECTED_IEEE:"0x"+pin,
        ZIGGURAT_URL:url,ZIGGURAT_PAN_ID:String(network.panID),ZIGGURAT_EXT_PAN_ID:ext.toString("hex")});
}
const checkBridge = require("./mqtt.test.cjs");

// A synthetic fenced export. No external state paths or live inputs.
async function handover() {
    const source = root+"/retired";
    await provision(1,source);
    const [ap] = aps;
    const config = fs.readFileSync(source+"/coordinator.conf","utf8");
    const key = configureClient(config);
    const oldWire = probe(ap);
    const zcl = Buffer.of(0x18,1,10,0,0,16,1);
    const oldFrame = report(key,ap,1,1,zcl);
    const state = Buffer.from(ap.firstState);
    state.writeBigUInt64BE(4096n,40);
    oldWire.copy(state,48,5,21); // learned remote sender and replay high
    const header = fs.readFileSync(source+"/coordinator.snapshot");
    assert(header.length===95 && header[0]===1 && header.subarray(17,25).equals(le(pin)));
    // v2 RouterSnapshot, one synthetic Trust Center key and address, a
    // relayer's NWK replay entry and a reserved APS sequence.
    header[0] = 2;
    header.writeUInt32LE(17000001,42);
    header.writeUInt32LE(17000002,81);
    const device = le("0200000000020001"), linkKey = crypto.randomBytes(16);
    const address = Buffer.concat([device,Buffer.of(1,0)]);
    const snapshot = Buffer.concat([header.subarray(0,85), Buffer.of(1,0),
        linkKey, Buffer.of(11,0,0,0,12,0,0,0,0), device, Buffer.of(0,0,1,0),
        address, Buffer.of(0,0,1,0), le(ap.id), Buffer.of(2,0,0,0,51)]);
    fs.writeFileSync(source+"/linux.state",state);
    fs.writeFileSync(source+"/coordinator.snapshot",snapshot);
    fs.writeFileSync(source+"/coord.eui",le(pin),{flag:"wx",mode:0o600});
    const hash = b => crypto.createHash("sha256").update(b).digest();
    const fingerprint = () => hash(Buffer.concat(["linux.state","coordinator.conf","coordinator.snapshot","coord.eui"]
        .map(name=>hash(fs.readFileSync(source+"/"+name)))));
    const expected = fingerprint(); // held outside the source by this test
    const seal = source+"/pilot.stopped";
    const fresh = {flag:"wx",mode:0o600};
    const original = fs.readFileSync(source+"/configure.bin");
    assert.equal(original.readInt8(82),-10);
    const apPin = hash(Buffer.concat([original.subarray(19,27),original.subarray(17,19),
        ap.firstState.subarray(0,40)])).toString("hex");
    for (const name of ["configure.bin","start.bin","backbone.key","peer.bin"]) {
        fs.unlinkSync(source+"/"+name);
    }
    const take = () => spawnSync("/srv/zloe-handover",["--retired",source,
        "--seal-sha256",expected.toString("hex"),"--ap-pin",apPin,"--output",dir,
        "--coordinator-eui",pin,"--coordinator-ip","10.0.0.2",
        "--router-eui",ap.id,"--router-nwk",hex(ap.nwk),"--router-ip","10.0.0.3"],
        {timeout:3500,killSignal:"SIGKILL",encoding:"utf8"});
    assert(take().status>0);
    fs.writeFileSync(seal,expected,fresh);
    fs.writeFileSync(source+"/pilot.retired",expected,fresh);
    fs.writeFileSync(source+"/pilot.active","",fresh);
    assert(take().status>0);
    fs.unlinkSync(source+"/pilot.active");
    fs.writeFileSync(source+"/linux.state",ap.firstState);
    assert(take().status>0);
    fs.writeFileSync(source+"/linux.state",state);
    const staged = take();
    assert.equal(staged.status,0,staged.stderr);
    assert(take().status>0);
    assert(!fs.existsSync(source+"/linux.state") && !fs.existsSync(source+"/coordinator.snapshot"));
    assert.equal(read("aps.txt").toString(),"v1\n"+ap.id+" 10.0.0.3:19790\n");
    assert(read("coordinator.conf").toString().endsWith("coordinator_ip=10.0.0.2\n"));
    const session = dir+"/"+ap.id+"/linux.state";
    // Only the emulated AP's UDP destination changes for isolated loopback.
    publish(aps);
    fs.renameSync(session+".floor",session+".saved");
    rejectStart(args,/invalid ZLS2 state/);
    fs.renameSync(session+".saved",session+".floor");
    await start();
    await inventory(aps);
    const moved = read("coordinator.snapshot");
    assert(moved[0]===2 && moved.readUInt32LE(42)>17000001 && moved.readUInt32LE(81)>17000002);
    assert(moved.at(-1)>=83,"Missing APS sequence reservation");
    await denied(ap,oldWire);
    const seen = [];
    client.on("zclPayload",m=>seen.push(m.data));
    const forward = async frame => {
        send(ap,packet(ap,ap,frame));
        await until(()=>ap.acks.has(ap.tx),"authenticated frame");
    };
    await forward(oldFrame); // fresh ZLS2 counter, stale NWK counter
    const next = Buffer.of(0x18,2,10,0,0,16,0);
    await forward(report(key,ap,1,2,next));
    await until(()=>seen.some(b=>b.equals(next)),"fresh device report");
    await checkBridge();
    assert(seen.length===1 && seen[0].equals(next));
    await stop();
    const saved = read("coordinator.snapshot");
    assert(saved.includes(linkKey) && saved.includes(address),"Lost Trust Center key or device mapping");
    assert(fs.readFileSync(session).readBigUInt64BE(56)===BigInt(ap.tx));
    console.log("Single-AP mixed handover, advancing leases, both replay checks and fresh report OK");
}

async function exerciseLoad(key) {
    await withPressure(async()=>{
        for (let i=0;i<rounds;i++) {
            await load(key,2*i+1,false);
            await load(key,2*i+2,true);
        }
    });
}

function initStandalone() {
    execFileSync(bin,["init",dir,"25"]);
    // Read only this newly generated fixture. Check the FABN2 empty replay
    // table and initial row tags before using its random PAN and key.
    const state = read("pan.state");
    assert(state.subarray(0,5).equals(Buffer.from("FABN\x02")) && state.readUInt32LE(5)===0);
    let offset = 9;
    function row(tag,length) {
        assert(state[offset++]===tag && offset+length<=state.length,"Unexpected initial PAN format");
        const value = state.subarray(offset,offset+length);
        offset += length;
        return value;
    }
    assert(row(1,1)[0]===0 && row(2,1)[0]===0); // coordinator at depth zero
    const pan = row(3,2).readUInt16LE();
    const epid = row(4,8);
    assert(row(5,2).readUInt16LE()===0);
    pin = Buffer.from(row(6,8)).reverse().toString("hex");
    setNetwork(pan,epid);
    const active = row(7,17);
    assert(active[0]===0);
    return active.subarray(1);
}

async function localEndpoints() {
    const query = (cluster,...body)=>client.sendZdo("0x"+pin,0,cluster,Buffer.from([0,...body]),false);
    assert.deepEqual(await query(5,0,0),[0,{nwkAddress:0,endpointList:[1]}]);
    assert.deepEqual(await query(4,0,0,1),[0,{nwkAddress:0,length:8,endpoint:1,
        profileId:260,deviceId:8,deviceVersion:0,inClusterList:[],outClusterList:[]}]);
    assert.equal((await query(4,0,0,0))[0],0x82); // INVALID_EP
    assert.equal((await query(4,0,0,2))[0],0x83); // NOT_ACTIVE
    for (const fields of [[5,0],[5,0,0,0],[5,1,0],[4,0,0],[4,0,0,1,0],[4,1,0,1]])
        await assert.rejects(query(...fields),/command 48 status 1$/);
}

async function standaloneLoad() {
    const key = initStandalone();
    for (let i=1;i<=count;i++) await provision(i);
    await start();
    await inventory(aps);
    await localEndpoints();
    await Promise.all(aps.map(ping));
    const last = await ping(aps[0]);
    console.log("Standalone coordinator, authenticated APs",aps.length);
    await exerciseLoad(key);
    await checkBridge(async()=>{
        await stop();
        const restart=performance.now();
        await start();
        await inventory(aps);
        await denied(aps[0],last);
        await Promise.all(aps.map(ping));
        console.log("Standalone SIGKILL restart, replay rejection and all AP probes, ms",
            Math.round(performance.now()-restart));
    });
    await stop();
}

async function run() {
    if (standalone) return standaloneLoad();
    if (count === 1) return handover();
    await provision(1);
    const initial = read("coordinator.snapshot");
    const key = configureClient(read("coordinator.conf"));
    rejectStart([...args,"--device","/dev/null"],/cannot be used/);
    rejectStart(args.map(s=>s===pin?"0200000000000def":s),/identity mismatch/);
    rejectStart(args.map(s=>s==="127.0.0.1:9999"?"0.0.0.0:9999":s),/loopback/);
    await start();
    await inventory([]);
    rejectStart(args,/lock|WouldBlock|temporarily unavailable/i);
    console.log("Managed Linux startup without RCP, exclusive lock, pinned identity and API restrictions OK");
    for (const n of [1,2,count]) {
        while (aps.length<n) await provision(aps.length+1);
        publish([...aps].reverse());
        await Promise.all([inventory(aps), (async()=>{
            if (n === 1) return;
            // Keep the first AP active across each atomic reload.
            for (let i=0;i<12;i++) {
                await ping(aps[0]);
                await sleep(50);
            }
        })()]);
        await Promise.all(aps.map(ping));
        console.log(n,n===1?"AP":"APs","enrolled, inventory and authenticated probes OK");
        if (n === 1) {
            // Raw commands exercise the server guard independently of the client.
            const group = Buffer.from("002a000401060001001e000300110101","hex");
            for (const index of [0, 7, 9, 11, 15]) {
                const invalid = Buffer.from(group);
                invalid[index] = 2;
                await assert.rejects(client.request(0x32,invalid),/status/);
            }
            await assert.rejects(client.request(0x32,Buffer.concat([group,Buffer.of(0)])),/status/);
            await client.sendZclFrameToGroup(42,{cluster:{ID:6},toBuffer:()=>group.subarray(13)});
            console.log("Single AP group broadcast confirmed by stack, invalid commands rejected");
        }
    }
    publish([aps[0],aps[0]]);
    await until(()=>logs.includes("reload rejected"),"invalid reload");
    await inventory(aps);
    await denied(aps[0],probe(aps[0],aps[1]));
    const old = await ping(aps[0]);
    await denied(aps[0],old);
    publish(aps.slice(1));
    await inventory(aps.slice(1));
    await denied(aps[0],probe(aps[0]));
    await ping(aps[1]);
    publish(aps);
    await inventory(aps);
    await denied(aps[0],old);
    const last = await ping(aps[0]);
    console.log("Rejected duplicate, spoof, replay and revoked AP. Healthy peer and re-enrollment OK");
    if (devices) await exerciseLoad(key);
    await checkBridge();
    await stop();
    const restart=performance.now();
    const lease = () => read("coordinator.floor").toString().trim().split(" ").slice(1).map(Number);
    const prior = lease();
    assert(prior.every(n=>n>0));
    await start();
    await inventory(aps);
    assert(lease().every((n,i)=>n>prior[i]));
    await denied(aps[0],last);
    await Promise.all(aps.map(ping));
    console.log("Restart checks through last AP probe, ms",Math.round(performance.now()-restart));
    await stop();
    const path = aps[0].id+"/linux.state";
    const saved = read(path);
    fs.writeFileSync(dir+"/"+path,aps[0].firstState);
    rejectStart(args,/invalid ZLS2 state/);
    fs.writeFileSync(dir+"/"+path,saved);
    fs.writeFileSync(dir+"/coordinator.snapshot",initial);
    rejectStart(args,/stale counter lease/);
    console.log("Crash restart, all peers, advancing leases, replay and stale AP and PAN state rejection OK");
}
run().catch(e=>{console.error(e.message,logs);process.exitCode=1;}).finally(()=>{
    server?.kill("SIGKILL");
    aps.forEach(ap=>ap.socket.close());
});
