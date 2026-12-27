// Mixed-stack fixture only. Both clients use the staged production adapter.
"use strict";
const assert = require("node:assert/strict");
const fs = require("node:fs");
const {setTimeout: delay} = require("node:timers/promises");
const Adapter = require("./node_modules/zigbee-herdsman/dist/adapter/ziggurat.cjs");
const {Observer} = require("./observe.cjs");
const [port, phase] = process.argv.slice(2);
const first = phase === "0";
const network = {channelList:[25],panID:0x1234,extendedPanID:Array(8).fill(0xaa),networkKey:Array(16).fill(0)};
const identity = byte => "0x" + byte.repeat(8);
process.env.ZIGGURAT_EXPECTED_IEEE = identity("01");
process.env.ZIGGURAT_LIGHTING = "1";
const connect = () => new Adapter(network,{path:"ws://127.0.0.1:"+port,adapter:"ziggurat"},null,{});
const monitor = connect();
delete process.env.ZIGGURAT_LIGHTING;
process.env.ZIGGURAT_ZCL = "1";
const client = connect();
const arrivals = [], tables = [], joins = [], reports = [], observed = [], sends = [], addresses = [];
const observer = new Observer((event,row)=>{
    if (event==="ingress" && row.kind==="report") arrivals.push(row);
    if (event==="table") tables.push(row.point);
    if (["gap","routes_unavailable","table_unavailable"].includes(event)) throw Error(event+" "+row.point);
    if (event==="join_or_rejoin") joins.push(row.via);
},new Map(),[process.env.ZIGGURAT_EXPECTED_IEEE],network.extendedPanID);

async function trial() {
    client.on("disconnected",()=>console.error("disconnected"));
    observer.attach(monitor);
    const [a,b] = await Promise.all([client.start(),monitor.start()]);
    assert.deepEqual([a,b],["resumed","resumed"]);
    await observer.refreshPoints(monitor);
    assert.equal(monitor.ingressEnabled,true);
    assert.equal(client.zclEnabled,true);
    assert.equal(monitor.zclEnabled,false);
    assert.equal(client.ingressEnabled,false);
    assert.deepEqual([...client.accessPoints].sort(),[[2,identity("02")],[3,identity("03")]]);
    assert.equal(observer.points.size,3);
    await assert.rejects(client.request(3),/status 3/); // no remote shutdown
    await assert.rejects(client.request(2,Buffer.from([0])),/status 1/);
    await assert.rejects(client.request(0x34,Buffer.from([10,0,1])),/status/); // no direct joins
    monitor.on("zclPayload", m=>observed.push(m.data[1]));
    client.on("zclPayload", ({address,data})=>{
        const tag = data[1];
        assert.deepEqual(data,Buffer.from([0x18,tag,10,0,0,16,1]));
        reports.push(tag);
        addresses.push(address);
        const id = identity(tag%2 ? "a1" : "a0");
        sends.push(client.unicast(address,6,1,1,Buffer.from([17,tag,1]),5000,null,id)
            .catch(err=>{console.error(err);process.exit(1);}));
    });
    if (first) await client.permitJoin(60);
    else {
        await observer.sample(monitor);
        assert(tables.includes("coordinator") && tables.includes(observer.point(2)) && tables.includes(observer.point(3)));
        console.log("Observer completed neighbor and route survey",tables.length);
        const {Zcl}=require("zigbee-herdsman");
        const identify=Zcl.Frame.create(1,0,true,undefined,66,"identify",3,{identifytime:1},{});
        await client.sendZclFrameToGroup(45,identify);
        await client.sendZclFrameToAll(1,identify,1,0xfffd);
        console.log("Group and broadcast Identify reached terminal confirmation");
    }
    fs.writeFileSync("clients-"+phase,"");
    while (sends.length<2 || observed.length<2) await delay(10);
    await Promise.all(sends);
    const expected = first ? [10,11] : [12,13];
    assert.deepEqual(reports,expected);
    assert.deepEqual(observed,expected);
    assert.notEqual(addresses[0],addresses[1]);
    for (const [i,address] of addresses.entries()) {
        const device = observer.devices.find(d=>d.nwk===address);
        assert(device);
        const rows = arrivals.filter(row=>row.id===device.id);
        assert(rows.length>0 && rows.every(row=>row.point===observer.point(i+2) &&
            row.clusterID===6 && row.endpoint===1 && row.observedAt));
    }
    console.log("Authenticated ingress verified for reports on both APs");
    if (first) fs.writeFileSync("children.json",JSON.stringify(addresses));
    else assert.deepEqual(addresses,JSON.parse(fs.readFileSync("children.json")));
    assert.deepEqual(joins,first ? [observer.point(2),observer.point(3)] : []);
    if (first) {
        await client.permitJoin(0);
        await delay(500); // permitJoin returns on enqueue
    }
    console.log("Adapter and observer received",expected,"and both unicasts got APS ACKs");
}
trial().finally(()=>Promise.all([client.stop(),monitor.stop()])).catch(err=>{
    console.error(err);
    process.exitCode=1;
});
