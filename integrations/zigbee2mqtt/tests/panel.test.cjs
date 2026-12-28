"use strict";
const {test}=require("node:test");
const assert=require("node:assert/strict");
const fs=require("node:fs");
const path=require("node:path");
const os=require("node:os");
const net=require("node:net");
const {once}=require("node:events");
const {setTimeout:delay}=require("node:timers/promises");
const {Aedes}=require("aedes");
const {Journal,Inventory,panel}=require("./panel.cjs");
const {Aliases}=require("./watch.cjs");
const coordinator="0x0200000000000001", owner={type:"Coordinator",ieee_address:coordinator};
const plug={ieee_address:"0x0200000000000002",friendly_name:"test/device",type:"Router"};
const id=new Aliases().get(plug.ieee_address), point="ap_1234567890abcdef";
function directory(t) {
    const root=fs.mkdtempSync(path.join(os.tmpdir(),"panel-"));
    t.after(()=>fs.rmSync(root,{recursive:true,force:true}));
    return root;
}

test("inventory follows membership and name changes without inheriting stale availability",()=>{
    const v=new Inventory("test",coordinator);
    assert.throws(()=>v.replace([]));
    assert.throws(()=>v.replace([{...owner,ieee_address:plug.ieee_address}]));
    assert.throws(()=>v.replace([owner,{...plug,friendly_name:"+"}]));
    assert.throws(()=>v.replace([owner,plug,plug]));
    v.replace([owner]);
    v.replace([owner,plug]);
    v.availability("test/test/device/availability","online");
    assert.equal(v.members[id].status,"online");
    v.replace([owner,{...plug,friendly_name:"new"}]);
    v.availability("test/test/device/availability","offline");
    assert.equal(v.members[id].status,"unknown");
    v.replace([owner]);
    assert.deepEqual(v.members,{});
    assert.deepEqual(v.changes.map(c=>c.event),["added","renamed","removed"]);
});

test("observer rotation, incomplete lines, LQI zero, invalidation and AP changes",async t=>{
    const root=directory(t),file=path.join(root,"observations.jsonl");
    const journal=new Journal();
    const line=(event,data={})=>JSON.stringify({event,utc:new Date().toISOString(),...data})+"\n";
    const ingress=line("ingress",{point,id,matchedBy:"nwk",payload:"private"});
    fs.writeFileSync(file,line("heartbeat")+line("access_points",{points:[point]})+
        line("neighbor",{id,point,lqi:0})+line("snapshot",{id,parent:point})+ingress.slice(0,-1));
    await journal.update(root);
    assert.equal(journal.stats.devices[id].radio_links[point].lqi,0);
    assert.deepEqual(journal.stats.ingress,{});
    fs.appendFileSync(file,"\n");
    await journal.update(root);
    assert.equal(journal.stats.ingress[point].count,1);
    fs.renameSync(file,file+".1");
    fs.writeFileSync(file,ingress+line("address_update",{id})+line("access_points",{points:[]})+line("gap"));
    await journal.update(root);
    assert.equal(journal.stats.devices[id].received.short_address,2);
    assert.deepEqual(journal.stats.points,[]);
    assert.deepEqual(journal.stats.devices[id].radio_links,{});
    assert.equal(journal.stats.stale,true);
    assert(!JSON.stringify(journal.stats).includes("private"));
});

test("AP packet gaps and missed surveys are independent of monitoring gaps",()=>{
    const s=new Journal().stats;
    function write(sec,event,data={}) {
        s.record({event,point,utc:new Date(sec*1000).toISOString(),...data});
    }
    write(0,"heartbeat");
    write(1,"ingress");
    write(2,"table_first_failure");
    write(3,"table",{ms:12});
    write(300,"heartbeat");
    write(301,"table_unavailable");
    write(302,"table_unavailable");
    write(303,"table_unavailable",{point:id});
    write(331,"ingress");
    write(600,"heartbeat");
    write(601,"table",{ms:23});
    write(672,"ingress");
    assert.deepEqual(s.activity.map(e=>e.event),["ap_table_missed","ap_table_restored","ap_packets_resumed"]);
    assert.equal(s.activity.at(-1).seconds,341);
    assert(s.activity.every(e=>e.id===point));
    write(700,"gap");
    write(900,"heartbeat");
    write(1010,"ingress");
    write(1500,"heartbeat");
    write(1501,"ingress");
    write(1502,"access_points",{points:[]});
    write(1800,"heartbeat");
    write(1801,"access_points",{points:[point]});
    write(1900,"ingress");
    assert.equal(s.activity.length,4);
    assert.equal(s.activity.at(-1).event,"gap");
    assert.equal(s.ingress[point].count,6);
});

test("read-only HTTP, live updates and MQTT inventory on a nested topic", {timeout:15000}, async t=>{
    const root=directory(t);
    const broker=await Aedes.createBroker();
    const tcp=net.createServer(broker.handle).listen(0,"127.0.0.1");
    await once(tcp,"listening");
    const base="test/lab",source="mqtt://127.0.0.1:"+tcp.address().port;
    const writes=[];
    broker.on("publish",({topic},client)=>{if(client)writes.push(topic);});
    const publish=(topic,value)=>new Promise(resolve=>broker.publish({
        topic:base+"/"+topic,payload:Buffer.from(JSON.stringify(value)??""),qos:0,retain:true},resolve));
    await publish("bridge/state",{state:"online"});
    await publish("bridge/devices",[owner,plug]);
    await publish("test/device/availability",{state:"online"});
    const server=panel(root,{server:source,base_topic:base,coordinator}).listen(0,"127.0.0.1");
    t.after(()=>{server.close();server.closeAllConnections();broker.close();tcp.close();});
    await once(server,"listening");
    const url="http://127.0.0.1:"+server.address().port;
    assert.equal((await fetch(url+"/stats",{headers:{Origin:"https://different.invalid"}})).status,403);
    assert.equal((await fetch(url+"/stats",{method:"POST"})).status,405);
    assert.equal((await fetch(url+"/observer.json")).status,404);
    assert.match(await (await fetch(url)).text(),/Zigbee Fabric/);
    const stream=await fetch(url+"/events");
    const reader=stream.body.getReader();
    async function wait(predicate) {
        while(true) {
            const {value}=await reader.read();
            assert.match(Buffer.from(value).toString(),/event: sync/);
            const {stats}=await (await fetch(url+"/stats")).json();
            assert(!JSON.stringify(stats).includes(plug.ieee_address));
            if(predicate(stats))return;
        }
    }
    await wait(s=>s.stale&&s.inventory_ok&&s.members[id]?.status==="online");
    await publish("test/device/availability");
    await wait(s=>s.inventory_ok&&s.members[id]?.status==="unknown");
    await publish("bridge/devices",[owner]);
    await wait(s=>s.inventory_ok&&!s.members[id]);
    await publish("bridge/state",{state:"offline"});
    await wait(s=>!s.inventory_ok);
    await reader.cancel();
    assert.deepEqual(writes,[]);
});
