"use strict";
const {test}=require("node:test");
const assert=require("node:assert/strict");
const {EventEmitter}=require("node:events");
const {Observer,table}=require("./observe.cjs");
const {Adapter}=require("./node_modules/zigbee-herdsman/dist/adapter/adapter.js");
const {fixture,expected,network,plug,addr,aps}=require("./fixture.cjs");
const targets=[{id:"sensor",nwk:addr,ieee:plug,router:false}];
const pilotInventory=new Map([[0x1111,"0x0101010101010101"]]);
const point="ap_1022fbca81a70493";
const pilot={async refreshAccessPoints(){return pilotInventory;}};
function create(devices=targets) {
    const events=[];
    const observer=new Observer((event,data)=>events.push({event,...data}),new Map(devices.map(d=>[d.ieee,d.id])));
    for (const d of devices) observer.identify(d.ieee,d.nwk,d.router,"table");
    events.length=0;
    return {events,observer};
}

test("quiet endpoint, ambiguous/missing tables and router next hop are not leaves or parent changes",async()=>{
    const {observer,events}=create([...targets,{id:"plug",nwk:3,ieee:"0x1234567890123456",router:true}]);
    const child={eui64:plug,nwkAddress:addr,deviceType:2,relationship:1,lqi:123};
    const entries=new Map([[0,[]],[0x1111,[child]],[3,[]]]);
    const adapter={...pilot,ready:true,async sendZdo(_,nwk,cluster) {
        assert.notEqual(nwk,addr);
        if (cluster===0x32) return [0,{startIndex:0,routingTableEntries:1,
            entryList:[{destinationAddress:3,nextHopAddress:0x1111,status:"ACTIVE"}]}];
        if (!entries.has(nwk)) throw Error("timeout");
        const entryList=entries.get(nwk);
        return [0,{startIndex:0,neighborTableEntries:entryList.length,entryList}];
    }};
    await observer.sample(adapter);
    entries.set(3,[child]);
    await observer.sample(adapter);
    entries.delete(0x1111);
    await observer.sample(adapter);
    entries.set(0x1111,[{...child,relationship:4}]);
    await observer.sample(adapter);
    observer.summary();
    assert.deepEqual(events.filter(e=>e.event==="snapshot" && e.id==="sensor").map(e=>e.parent),[point,null,null,"plug"]);
    assert(events.some(e=>e.event==="snapshot" && e.id==="plug" && e.hop===point && e.parent===null));
    assert.equal(events.filter(e=>e.event==="parent_change").length,1);
    assert.equal(events.filter(e=>e.event==="table_unavailable").length,1);
    assert(events.filter(e=>e.event==="summary").every(e=>e.frames===0 && e.leaves===0));
    assert(!JSON.stringify(events).includes(plug));
});

test("live adapter decodes join parent, leave reason, LQI child and active route over fixture WebSocket",async t=>{
    const lab=await fixture();
    t.after(()=>lab.close());
    process.env.ZIGGURAT_EXPECTED_IEEE=expected;
    process.env.ZIGGURAT_TEST_WRITES="0";
    const a=await Adapter.create({...network,networkKey:Array(16).fill(0)},{adapter:"ziggurat",path:lab.url},"",{});
    t.after(()=>a.stop());
    const {observer,events}=create();
    observer.attach(a);
    await a.start();
    assert.equal(a.ingressEnabled,false); // an older coordinator ignores the subscription
    await observer.refreshPoints(a);
    lab.override=({ws,reply,confirm,nwk,cluster,data})=>{
        const entry=cluster===0x31 ? [...network.extendedPanID,128,112,96,80,64,48,32,16,225,50,18,0,1,183] :
            [225,50,0,17,17];
        ws.send(aps(nwk,cluster|0x8000,0,0,[data[0],0,1,0,1,...entry]));
        reply(17);confirm(17);
    };
    lab.ws.send(Buffer.from([33,3,0,225,50,3,128,112,96,80,64,48,32,16,1,17,17,...Array(8).fill(0)]));
    lab.join();
    lab.report(1);
    const [row]=await table(a,0,0x31);
    assert.equal(row.relationship,1);
    assert.equal(row.deviceType,2);
    assert.equal(row.eui64,plug);
    assert.equal((await table(a,0,0x32))[0].status,"ACTIVE");
    assert.deepEqual(events.map(e=>e.event),["leave","address_update","join_or_rejoin","first_frame_after_leave","frame"]);
    assert.equal(events[0].reason,1);
    assert.equal(events[0].rejoin,true);
    assert.equal(events[2].via,point);
    assert.equal(events.at(-1).kind,"report");
    assert.deepEqual(lab.history,[126,2,1,125,48,48]);
});

test("reject inconsistent pages and stop attribution after address reuse",async()=>{
    const row={nwkAddress:123};
    const a=new EventEmitter();
    a.sendZdo=async(_,nwk,cluster,b)=>[0,{neighborTableEntries:2,startIndex:b[1],entryList:[row]}];
    await assert.rejects(table(a,0,0x31));
    const {observer,events}=create();
    observer.attach(a);
    a.emit("labJoin",{ieeeAddr:"0x0000000000000011",networkAddress:addr,parent:0});
    a.emit("zclPayload",{address:addr});
    assert.deepEqual(events.map(e=>e.event),["address_conflict","discovered","join_or_rejoin","frame"]);
    assert.equal(observer.devices[0].frames,0);
    assert.equal(observer.devices[1].frames,1);
    assert.throws(()=>create([...targets,{...targets[0],ieee:"0x0000000000000011"}]));
});

test("router changes require known active hops in adjacent route tables",async()=>{
    const {observer,events}=create([{...targets[0],id:"plug",router:true}]);
    const inventory=new Map([[101,"0x0101010101010101"],[102,"0x0202020202020202"]]);
    let hop;
    const a={ready:true,async refreshAccessPoints(){return inventory;},async sendZdo(_,nwk,cluster){
        if (cluster===0x32) return [0,{startIndex:0,routingTableEntries:1,
            entryList:[{destinationAddress:addr,nextHopAddress:hop,status:"ACTIVE"}]}];
        if (hop===null && nwk===101) throw Error("timeout");
        return [0,{startIndex:0,neighborTableEntries:0,entryList:[]}];
    }};
    for (hop of [101,101,102,999,101,null,102,102]) await observer.sample(a);
    assert.deepEqual(events.filter(e=>e.event.endsWith("_change")),
        [{event:"route_change",id:"plug",from:observer.point(101),to:observer.point(102)}]);
});

test("two complete misses count one absence, observer failure interrupts a streak",async()=>{
    const {observer,events}=create();
    let present=true;
    const a={...pilot,ready:true,async sendZdo(_,nwk,cluster){
        if (cluster===0x32) return [0,{startIndex:0,routingTableEntries:0,entryList:[]}];
        if (nwk===0x1111 && present===null) throw Error("unavailable");
        const entryList=nwk===0x1111 && present?[{nwkAddress:addr,eui64:plug,relationship:1,deviceType:2}]:[];
        return [0,{startIndex:0,neighborTableEntries:entryList.length,entryList}];
    }};
    for (present of [true,false,null,false]) await observer.sample(a);
    assert(!events.some(e=>e.event==="child_missing"));
    observer.gap(600000);
    await observer.sample(a);
    assert(!events.some(e=>e.event==="child_missing"));
    const bus=new EventEmitter();
    observer.attach(bus);
    bus.emit("labJoin",{ieeeAddr:plug,networkAddress:addr,parent:0x1111,type:2});
    await observer.sample(a);
    assert(!events.some(e=>e.event==="child_missing"));
    for (present of [false,false,true]) await observer.sample(a);
    observer.summary();
    assert.equal(events.filter(e=>e.event==="child_visible_again").length,1);
    assert.equal(events.at(-1).absences,1);
    assert.equal(events.at(-1).leaves,0);
});

test("AP inventory follows same-PAN routers recursively and excludes infrastructure and foreign rows",async()=>{
    const events=[],seen=[];
    const pan=network.extendedPanID;
    const observer=new Observer((event,data)=>events.push({event,...data}),new Map(),[expected],pan);
    const sensor="0x0404040404040404";
    const row=(nwkAddress,eui64,deviceType=1)=>({nwkAddress,eui64,deviceType,relationship:1,extendedPanId:pan});
    const rows=new Map([[0,[row(0x1111,expected)]],[0x1111,[row(addr,plug),row(7,expected),
        {...row(5,"0x1212121212121212"),extendedPanId:Array(8).fill(0)},
        row(6,"0xffffffffffffffff"),{...row(9,"0x2222222222222222"),relationship:4}]],
        [addr,[row(2,sensor,2),row(0x1111,expected)]]]);
    const a={...pilot,ready:true,async sendZdo(_,nwk,cluster){
        if (cluster===0x32) return [0,{startIndex:0,routingTableEntries:0,entryList:[]}];
        seen.push(nwk);
        const entryList=rows.get(nwk);
        return [0,{startIndex:0,neighborTableEntries:entryList.length,entryList}];
    }};
    await observer.sample(a);
    await observer.sample(a);
    assert.deepEqual(seen,[0,0x1111,addr,0,0x1111,addr]);
    assert.equal(events.filter(e=>e.event==="discovered").length,2);
    assert.equal(observer.devices[1].parent,observer.devices[0].id);
    assert(!JSON.stringify(events).includes(sensor));
});

test("AP identity survives renumbering and an interrupted sweep cannot publish a false move",async()=>{
    const {observer,events}=create();
    const ap1="0x0101010101010101",ap2="0x0202020202020202";
    const child={eui64:plug,nwkAddress:addr,deviceType:2,relationship:1,lqi:143};
    let inventory=new Map([[101,ap1],[102,ap2]]), parent=101, reload;
    const seen=[];
    const a={ready:true,async refreshAccessPoints(){return inventory;},async sendZdo(_,nwk,cluster){
        if (cluster===0x32) {
            if (reload) inventory=reload;
            return [0,{startIndex:0,routingTableEntries:1,entryList:[
                {destinationAddress:addr,nextHopAddress:102,status:"ACTIVE"}]}];
        }
        seen.push(nwk);
        const entryList=nwk===0?[...inventory].map(([nwkAddress,eui64])=>({nwkAddress,eui64,deviceType:1,relationship:2}))
            :nwk===parent?[child]:[];
        return [0,{startIndex:0,neighborTableEntries:entryList.length,entryList}];
    }};
    await observer.sample(a);
    assert.deepEqual(seen,[0,101,102]);
    const first=observer.point(101),second=observer.point(102);
    assert.notEqual(first,second);
    assert.equal(events.at(-1).parent,first);
    assert.equal(events.at(-1).hop,second);
    parent=102;
    reload=new Map([[103,ap1],[102,ap2]]);
    await observer.sample(a);
    assert.equal(events.at(-1).event,"gap");
    assert.equal(observer.point(103),first);
    parent=103;
    await observer.sample(a);
    assert.equal(events.at(-1).parent,first);
    assert(!events.some(e=>e.event==="parent_change"));
    parent=102;
    await observer.sample(a);
    assert.equal(events.at(-1).parent,second);
    assert.equal(events.filter(e=>e.event==="parent_change").length,1);
    assert.equal(observer.devices.length,1);
    assert(!JSON.stringify(events).includes(ap1));
    assert(!JSON.stringify(events).includes(ap2));
    assert.equal(observer.identify("0x0303030303030303",0x1111,true,"join").nwk,0x1111);
});

test("automatic join, announcement, address move, leave and rejoin preserve one history",()=>{
    const {observer,events}=create([]);
    const a=new EventEmitter();
    observer.attach(a);
    const join={ieeeAddr:plug,networkAddress:addr,parent:0x1111,type:0};
    a.emit("labJoin",join);
    a.emit("zclPayload",{address:addr});
    a.emit("zdoResponse",0x13,[0,{eui64:plug,nwkAddress:89,capabilities:{deviceType:0}}]);
    a.emit("zclPayload",{address:addr});
    a.emit("zclPayload",{address:89});
    a.emit("labLeave",{...join,networkAddress:89,rejoin:true,reason:1});
    assert.equal(observer.identify(plug,89,false,"table"),undefined);
    a.emit("labJoin",{...join,networkAddress:90,type:2});
    a.emit("zclPayload",{address:90});
    observer.summary();
    assert.equal(observer.devices.length,1);
    const summary=events.at(-1);
    assert.equal(summary.frames,3);
    assert.equal(summary.announcements,1);
    assert.equal(summary.joins,2);
    assert.equal(summary.leaves,1);
    assert.equal(summary.router,false);
    assert.equal(observer.unknownFrames,1);
    assert(!JSON.stringify(events).includes(plug));
});

test("frame history separates reports from replies without recording values or guessing ingress",()=>{
    const {Zcl}=require("zigbee-herdsman");
    const {observer,events}=create();
    const a=new EventEmitter();
    observer.attach(a);
    for (const bytes of [[24,5,10],[24,6,1],[24,7,11],[25,8,10],[28,2,1,9,10],null]) {
        const header=bytes ? Zcl.Header.fromBuffer(Buffer.from(bytes)) : undefined;
        a.emit("zclPayload",{address:addr,endpoint:1,clusterID:6,header,linkquality:255,data:Buffer.from("private")});
    }
    assert.deepEqual(events,["report","read_response","default_response","other","other","unknown"]
        .map(kind=>({event:"frame",id:"sensor",endpoint:1,clusterID:6,kind})));
});

test("routing failures and an empty table preserve independent child evidence",async()=>{
    const {observer,events}=create();
    const child={eui64:plug,nwkAddress:addr,deviceType:2,relationship:1,lqi:123};
    let hop;
    const a={...pilot,ready:true,async sendZdo(_,nwk,cluster){
        if (cluster===0x32) {
            if (hop===null) throw Error("timeout");
            const entryList=hop ? [{destinationAddress:addr,nextHopAddress:hop,status:"ACTIVE"}] : [];
            return [0,{startIndex:0,routingTableEntries:entryList.length,entryList}];
        }
        const entryList=nwk===0x1111 ? [child] : [];
        return [0,{startIndex:0,neighborTableEntries:entryList.length,entryList}];
    }};
    for (hop of [0x1111,null,0,123]) await observer.sample(a);
    const rows=events.filter(e=>e.event==="snapshot");
    assert(rows.every(r=>r.complete && r.parent===point));
    assert.deepEqual(rows.map(r=>r.routeStatus),["active","unavailable","no_active_route","unknown_hop"]);
    assert.deepEqual(rows.map(r=>r.hop),[point,"unknown","unknown","unknown"]);
    assert.deepEqual(events.filter(e=>["routes_retry","routes_unavailable"].includes(e.event))
        .map(e=>[e.event,e.attempt,e.reason]),[["routes_retry",1,"request"],["routes_unavailable",2,"request"]]);
    assert(!events.some(e=>["child_missing","leave","parent_change","route_change"].includes(e.event)));
});

test("a new owner of a short address cannot inherit an in-flight route",async()=>{
    const {observer,events}=create();
    const a={...pilot,ready:true,async sendZdo(_,nwk,cluster){
        if (cluster!==0x32) return [0,{startIndex:0,neighborTableEntries:0,entryList:[]}];
        observer.identify("0x0303030303030303",addr,true,"announce");
        return [0,{startIndex:0,routingTableEntries:1,
            entryList:[{destinationAddress:addr,nextHopAddress:0x1111,status:"ACTIVE"}]}];
    }};
    await observer.sample(a);
    const rows=events.filter(e=>e.event==="snapshot");
    assert.equal(rows.length,2);
    assert(rows.every(r=>!r.complete && r.hop==="unknown" && r.routeStatus==="unavailable"));
});

test("ingress is independent of APS delivery and never attributes a conflicting short address",()=>{
    const {observer,events}=create();
    const bus=new EventEmitter();
    observer.attach(bus);
    const ap="0x0404040404040404";
    const row={ap,address:addr,sequence:7,kind:"report",endpoint:1,clusterID:6,observedAt:"2026-12-15T21:00:00.000Z"};
    for (const source of [plug,null,"0x0505050505050505"]) bus.emit("fabricIngress",{...row,source});
    assert.deepEqual(events.map(e=>[e.event,e.id,e.matchedBy]),[
        ["ingress","sensor","ieee"],["ingress","sensor","nwk"],["ingress",null,null]]);
    assert(events.every(e=>/^ap_[0-9a-f]{16}$/.test(e.point) && e.point===events[0].point));
    assert(!JSON.stringify(events).includes("0x"));
    assert.equal(observer.devices[0].frames,0);
    bus.emit("zclPayload",{address:addr,endpoint:1,clusterID:6});
    assert.deepEqual(events.at(-1),{event:"frame",id:"sensor",endpoint:1,clusterID:6,kind:"unknown"});
});

test("a timed-out neighbor read retries once from page zero without blocking other routers",async t=>{
    const timers=require("node:timers/promises");
    let now=0;
    t.mock.method(performance,"now",()=>now);
    t.mock.method(timers,"setTimeout",async ms=>{assert.equal(ms,9300);now+=ms;});
    const {observer,events}=create([...targets,{id:"plug",nwk:3,ieee:"0x1234567890123456",router:true}]);
    const reads=[];
    const adapter={...pilot,ready:true,async sendZdo(_,nwk,cluster,b){
        if (cluster===0x32) return [0,{startIndex:0,routingTableEntries:0,entryList:[]}];
        reads.push([nwk,b[1],now]);
        if (nwk===0x1111 && reads.length===2)
            return [0,{startIndex:0,neighborTableEntries:2,entryList:[{nwkAddress:5}]}];
        if (b[1]) throw Object.assign(Error(),{code:"ETIMEDOUT"});
        if (nwk===3) now+=700;
        const entryList=nwk===0x1111?[{nwkAddress:addr,eui64:plug,relationship:1,deviceType:2,lqi:55}]:[];
        return [0,{startIndex:0,neighborTableEntries:entryList.length,entryList}];
    }};
    await observer.sample(adapter);
    assert.deepEqual(reads,[[0,0,0],[0x1111,0,0],[0x1111,1,0],[3,0,0],[0x1111,0,10000]]);
    assert.equal(events.find(e=>e.event==="table_first_failure").point,point);
    assert.equal(events.filter(e=>e.event==="table_unavailable").length,0);
    assert.equal(events.find(e=>e.event==="table" && e.point===point).attempt,2);
    assert.deepEqual(events.find(e=>e.event==="table_stats"),
        {event:"table_stats",attempted:3,firstFailures:1,timeouts:1,retries:1,recovered:1});
    assert.equal(events.find(e=>e.event==="snapshot" && e.id==="sensor").parent,point);
});

test("neighbor retries stop on second timeout, address reuse, inventory change or shutdown",async t=>{
    let onWait;
    t.mock.method(require("node:timers/promises"),"setTimeout",async()=>onWait());
    for (const mode of ["timeout","reuse","inventory","stop","invalid"]) {
        const {observer,events}=create([{...targets[0],router:true}]);
        let calls=0,expired=false,inventory=pilotInventory;
        onWait=()=>{
            if (mode==="reuse") observer.identify("0x0303030303030303",addr,true,"announce");
            if (mode==="inventory") inventory=new Map();
            if (mode==="stop") expired=true;
        };
        const adapter={ready:true,async refreshAccessPoints(){return inventory;},async sendZdo(_,nwk,cluster){
            if (cluster===0x32) return [0,{startIndex:0,routingTableEntries:0,entryList:[]}];
            if (nwk!==addr) return [0,{startIndex:0,neighborTableEntries:0,entryList:[]}];
            calls++;
            if (mode==="invalid") return [0,{startIndex:1,neighborTableEntries:0,entryList:[]}];
            throw Object.assign(Error(),{code:"ETIMEDOUT"});
        }};
        await observer.sample(adapter,()=>expired);
        assert.equal(calls,mode==="timeout"?2:1);
        assert.equal(events.filter(e=>e.event==="table_first_failure").length,1);
        assert.equal(events.filter(e=>e.event==="table_unavailable").length,["timeout","invalid"].includes(mode)?1:0);
        assert(!events.some(e=>e.event==="snapshot" && e.complete));
        if (mode==="timeout") assert.deepEqual(events.find(e=>e.event==="table_stats"),
            {event:"table_stats",attempted:3,firstFailures:1,timeouts:1,retries:1,recovered:0});
    }
});

test("a missing router cannot suppress other routes or positive child evidence",async()=>{
    const {observer,events}=create([...targets,
        {id:"online",ieee:"0x1111111111111111",nwk:3,router:true},
        {id:"offline",ieee:"0x2222222222222222",nwk:4,router:true}]);
    let nextHopAddress=0x1111;
    const adapter={...pilot,ready:true,async sendZdo(_,nwk,cluster){
        if (cluster===0x32) return [0,{startIndex:0,routingTableEntries:1,
            entryList:[{destinationAddress:3,nextHopAddress,status:"ACTIVE"}]}];
        if (nwk===4) throw Error("unavailable");
        const entryList=nwk===3?[{nwkAddress:addr,eui64:plug,relationship:1,deviceType:2,lqi:47}]:[];
        return [0,{startIndex:0,neighborTableEntries:entryList.length,entryList}];
    }};
    await observer.sample(adapter);
    nextHopAddress=4;
    await observer.sample(adapter);
    assert.deepEqual(events.find(e=>e.event==="neighbor_coverage"),
        {event:"neighbor_coverage",expected:4,received:3,missing:["offline"],complete:false});
    assert.deepEqual(events.find(e=>e.event==="route_change"),{event:"route_change",id:"online",from:point,to:"offline"});
    const snapshot=id=>events.find(e=>e.event==="snapshot" && e.id===id);
    assert.equal(snapshot("sensor").observedParent,"online");
    assert.equal(snapshot("sensor").neighborStatus,"observed");
    assert.equal(snapshot("sensor").parent,null);
    assert.equal(snapshot("online").neighborStatus,"reported");
    assert.equal(snapshot("offline").neighborStatus,"unavailable");
    assert(!events.some(e=>["child_missing","parent_change"].includes(e.event)));
});

test("a changed local route page restarts once, discards partial rows and records why",async()=>{
    const {observer,events}=create([{...targets[0],router:true}]);
    const calls=[];
    const adapter={...pilot,ready:true,async sendZdo(_,nwk,cluster,b){
        if (cluster===0x31) return [0,{startIndex:0,neighborTableEntries:0,entryList:[]}];
        calls.push([nwk,b[1]]);
        return [0,{startIndex:b[1],routingTableEntries:calls.length===1?2:1,
            entryList:b[1]?[]:[{destinationAddress:addr,nextHopAddress:calls.length===1?99:0x1111,status:"ACTIVE"}]}];
    }};
    await observer.sample(adapter);
    assert.deepEqual(calls,[[0,0],[0,1],[0,0]]);
    assert.equal(events.find(e=>e.event==="routes_retry").reason,"size_changed");
    assert.equal(events.find(e=>e.event==="routes_read").attempt,2);
    assert.equal(events.at(-1).hop,point);
    assert.equal(events.at(-1).complete,true);
});
