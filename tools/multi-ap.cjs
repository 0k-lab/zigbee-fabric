// Isolated Linux integration. Only synthetic APs and throwaway keys on tmpfs.
"use strict";
const assert = require("node:assert/strict");
const fs = require("node:fs");
const {spawn, spawnSync, execFileSync} = require("node:child_process");
const {once} = require("node:events");
const {setTimeout: sleep} = require("node:timers/promises");
const dgram = require("node:dgram");
const net = require("node:net");
const crypto = require("node:crypto");
const Adapter = require("./node_modules/zigbee-herdsman/dist/adapter/ziggurat.cjs");
const count = Number(process.argv[2]);
const base = 0x3140;
assert(Number.isInteger(count) && count >= 3 && base + count < 0xfff8);
const dir = "/tmp/path1";
const pin = "0200000000000abc";
const url = "ws://127.0.0.1:9999";
const bin = "/srv/ziggurat";
const args = ["--fabric",dir,"--coordinator-eui",pin,"--zloe-security","psk","--zloe-port","19790",
    "--listen","127.0.0.1:9999","--log-level","info"];
const aps = [];
const read = name => fs.readFileSync(dir+"/"+name);
let ext, server, client, network, logs = "";
const le = text => Buffer.from(text,"hex").reverse();
const hex = n => n.toString(16).padStart(4,"0");

async function provision(i) {
    const id = "020000000001" + hex(i);
    const nwk = base + i;
    execFileSync("/srv/zloe-provision",["--fabric",dir,"--output",dir+"/"+id,
        "--coordinator-eui",pin,"--coordinator-ip","127.0.0.1","--channel","25",
        "--router-eui",id,"--router-nwk",hex(nwk)]);
    const socket = dgram.createSocket("udp4");
    socket.bind(0,"127.0.0.1");
    await once(socket,"listening");
    const key = read(id+"/backbone.key");
    const ap = {id,nwk,socket,key,row:id+" 127.0.0.1:"+socket.address().port+"\n",acks:[],tx:0};
    if (i === 1) ap.firstState = read(id+"/linux.state");
    socket.on("message", wire => {
        const aad = wire.subarray(0,23);
        assert.equal(aad.subarray(0,5).toString(),"ZLS2\x02");
        const parser = cipher(ap,aad,false);
        parser.setAuthTag(wire.subarray(-16));
        const msg = Buffer.concat([parser.update(wire.subarray(23,-16)),parser.final()]);
        assert(msg.subarray(9,17).equals(le(pin)));
        assert(msg.subarray(19,27).equals(ext));
        if (msg[3] === 1) ap.acks.push(msg.readUInt32LE(5));
    });
    aps.push(ap);
}
function cipher(ap,aad,encrypt) {
    const secret = crypto.createHmac("sha256",ap.key).update(aad.subarray(0,13)).digest();
    const nonce = Buffer.concat([Buffer.alloc(4),aad.subarray(13,21)]);
    const create = encrypt ? crypto.createCipheriv : crypto.createDecipheriv;
    return create("aes-256-gcm",secret,nonce).setAAD(aad);
}
function probe(ap,as=ap) {
    const data = Buffer.alloc(27);
    data.write("ZL\x02\x04\x01");
    data.writeUInt32LE(++ap.tx,5);
    le(as.id).copy(data,9);
    data.writeUInt16LE(as.nwk,17);
    ext.copy(data,19);
    const aad = Buffer.alloc(23);
    aad.write("ZLS2\x02");
    aad.writeBigUInt64BE(0x8000000000000000n + BigInt(ap.nwk),5);
    aad.writeBigUInt64BE(BigInt(ap.tx),13);
    aad.writeUInt16BE(data.length,21);
    const enc = cipher(ap,aad,true);
    return Buffer.concat([aad,enc.update(data),enc.final(),enc.getAuthTag()]);
}
const send = (ap,wire) => ap.socket.send(wire,19790,"127.0.0.1");
async function until(check,label) {
    for (let i=0;i<100;i++) {
        if (await check()) return;
        await sleep(50);
    }
    throw Error("Timed out: "+label);
}
async function ping(ap) {
    const msg = probe(ap);
    send(ap,msg);
    await until(()=>ap.acks.includes(ap.tx),"ZLS2 ACK");
    return msg;
}
async function denied(ap,wire) {
    const before = ap.acks.length;
    send(ap,wire);
    await sleep(200);
    assert.equal(ap.acks.length,before);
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
    },"managed startup");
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
async function run() {
    await provision(1);
    const initial = read("coordinator.snapshot");
    const conf = Object.fromEntries(read("coordinator.conf").toString().trim().split("\n").map(row=>row.split("=")));
    ext = le(conf.epid);
    network = {panID:parseInt(conf.pan,16),extendedPanID:[...ext],networkKey:Array(16).fill(0),channelList:[25]};
    Object.assign(process.env,{ZIGGURAT_PILOT:"1",ZIGGURAT_EXPECTED_IEEE:"0x"+pin,
        ZIGGURAT_URL:url,ZIGGURAT_PAN_ID:String(network.panID),ZIGGURAT_EXT_PAN_ID:ext.toString("hex")});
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
    const mqtt = spawn(process.execPath,["-e","require('./mqtt.test.cjs')"],{stdio:"inherit"});
    assert.equal((await once(mqtt,"exit"))[0],0);
    await stop();
    const lease = () => read("coordinator.floor").toString().trim().split(" ").slice(1).map(Number);
    const prior = lease();
    assert(prior.every(n=>n>0));
    await start();
    await inventory(aps);
    assert(lease().every((n,i)=>n>prior[i]));
    await denied(aps[0],last);
    await Promise.all(aps.map(ping));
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
