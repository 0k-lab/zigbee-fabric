"use strict";
const {test} = require("node:test");
const assert = require("node:assert/strict");
const {once} = require("node:events");
const {Adapter} = require("./node_modules/zigbee-herdsman/dist/adapter/adapter.js");
const {Zcl} = require("zigbee-herdsman");
const {fixture,network,expected,plug,addr,aps,fabric} = require("./fixture.cjs");

process.env.ZIGGURAT_EXPECTED_IEEE = expected;
const create = (path,overrides={},adapter="fabric") => Adapter.create({...network, networkKey:Array(16).fill(0), ...overrides},
    {adapter,path}, "", {});

test("both managed adapter names are valid and preserve the legacy configuration", async t=>{
    const ids = require("zigbee2mqtt/dist/util/settings.schema.json").properties.serial.properties.adapter.enum;
    for (const id of ["fabric","ziggurat"]) {
        assert(ids.includes(id));
        const lab = await fixture();
        t.after(()=>lab.close());
        const client = await create(lab.url,{},id);
        try {
            await client.start();
            assert.equal(client.identity,expected);
        } finally { await client.stop(); }
    }
});
async function setup(t, writes = true) {
    const lab = await fixture();
    t.after(()=>lab.close());
    process.env.ZIGGURAT_TEST_WRITES = writes ? "1" : "0";
    const adapter = await create(lab.url);
    await adapter.start();
    t.after(()=>adapter.stop());
    const send = (cmd="read",timeout=400) => {
        const frame = cmd === "read" ? Zcl.Frame.create(0,0,false,undefined,22,cmd,6,[{attrId:0}],{}) :
            Zcl.Frame.create(1,0,false,undefined,22,cmd,6,{},{});
        return adapter.sendZclFrameToEndpoint(plug,addr,1,frame,timeout,false,true);
    };
    return {adapter,lab,send};
}

test("read-only profile blocks joins, binds and relay commands before the socket",async t=>{
    const {lab,adapter:a,send} = await setup(t,false);
    await assert.rejects(a.permitJoin(60),/Read-only/);
    await assert.rejects(a.sendZdo(plug,addr,0x21,Buffer.from([0]),false),/Read-only/);
    await assert.rejects(send("on"),/Read-only/);
    assert.deepEqual(lab.history,[126,2,1]);
    assert.equal((await send()).data.at(-1),0);
    assert.equal(a.waiters.size,0);
});

async function lighting(t) {
    const lab = await fixture();
    t.after(()=>lab.close());
    process.env.ZIGGURAT_TEST_WRITES = "0";
    process.env.ZIGGURAT_LIGHTING = "1";
    t.after(()=>delete process.env.ZIGGURAT_LIGHTING);
    lab.revision = fabric;
    const adapter = await create(lab.url);
    t.after(()=>adapter.stop());
    await adapter.start();
    return {adapter,lab};
}

test("lighting policy rejects mixed firmware and all conflicting policies",async t=>{
    const {lab}=await lighting(t);
    for (const revision of [undefined,fabric.replace("POSIX-fabric","POSIX"),fabric+"; POSIX-fabric; fake"]) {
        lab.revision=revision;
        await assert.rejects((await create(lab.url)).start(),/Linux fabric/);
    }
    for (const key of ["ZIGGURAT_PILOT","ZIGGURAT_BENCH_TARGETS","ZIGGURAT_TEST_WRITES"]) {
        process.env[key]="1";
        try { await assert.rejects(create(lab.url),/Conflicting/); }
        finally { delete process.env[key]; }
    }
});

test("lighting pins color reporting, binding destination, groups and AP identities",async t=>{
    const {adapter:a,lab}=await lighting(t);
    const {Zdo}=require("zigbee-herdsman");
    const unbind=Zdo.Buffalo.buildRequest(true,0x22,plug,1,0x300,Zdo.UNICAST_BINDING,expected,0,1);
    const invalid=Buffer.from(unbind); invalid[13]^=1;
    await assert.rejects(a.sendZdo(plug,addr,0x22,invalid,false),/Read-only/);
    const send=(cluster,data,address=addr,id=plug)=>a.unicast(address,cluster,1,1,
        Buffer.from(data,"hex"),200,a.watch(()=>false,200),id);
    for (const [cluster,bytes] of [[4,"110400000000"],[4,"1104022d00"],[4,"110403ffff"],
        [4,"110404"],[8,"1104042000000001"],[0x300,"110407"],[0x300,"150407000000000000"],
        [0x300,"100406000700210a00e8fd0000"],[0x300,"100400ffff"]])
        await assert.rejects(send(cluster,bytes),/Read-only/);
    await assert.rejects(send(8,"110404200000",0x1111),/Read-only/);
    await assert.rejects(send(8,"110404200000",addr,"0x0101010101010101"),/Read-only/);
    assert.deepEqual(lab.history,[126,2,1,125]);
    assert.equal((await a.sendZdo(plug,addr,0x22,unbind,false))[0],0);
    lab.override=({ws,reply,confirm,data})=>{
        reply(17);confirm(17);confirm(18);
        ws.send(aps(addr,4,1,1,[25,data[1],0,0,46,0]));
    };
    const add=Zcl.Frame.create(1,0,true,undefined,4,"add",4,{groupid:45,groupname:""},{});
    await assert.rejects(a.sendZclFrameToEndpoint(plug,addr,1,add,200,false,true),/Groups response/);
});

test("lighting groupcast requires a terminal broadcast verdict and never retries",async t=>{
    const {adapter:a,lab}=await lighting(t);
    const frame=(cmd,disable=true)=>Zcl.Frame.create(1,0,disable,undefined,3,cmd,6,{},{});
    for (const id of [-1,0,1.5,0xfff8,65535]) await assert.rejects(a.sendZclFrameToGroup(id,frame("on")));
    await assert.rejects(a.sendZclFrameToGroup(45,frame("off"),2));
    await assert.rejects(a.sendZclFrameToGroup(45,frame("toggle")));
    await assert.rejects(a.sendZclFrameToGroup(45,frame("on",false)));
    assert.deepEqual(lab.history,[126,2,1,125]);
    lab.delayGroup=true;
    let settled=false;
    const sent=a.sendZclFrameToGroup(45,frame("on")).finally(()=>{settled=true;});
    for(let i=0;i<100 && !lab.confirmGroup;i++) await new Promise(resolve=>setTimeout(resolve,5));
    assert.deepEqual(lab.group,{id:45,cluster:6,data:Buffer.from([17,3,1])});
    await new Promise(resolve=>setTimeout(resolve,10));
    assert.equal(settled,false);
    lab.confirmGroup(6);
    await assert.rejects(sent,/status 6/);
    assert.equal(lab.history.filter(x=>x===50).length,1);
    lab.delayGroup=false;
    const color=Zcl.Frame.create(1,0,true,undefined,3,"moveToHueAndSaturation",0x300,
        {hue:64,saturation:127,transtime:3},{});
    await a.sendZclFrameToGroup(45,color);
    assert.deepEqual([...lab.group.data],[17,3,6,64,127,3,0]);
});

test("pilot permits bounded admission and only standard individual On/Off commands",async t=>{
    process.env.ZIGGURAT_PILOT="1";
    t.after(()=>delete process.env.ZIGGURAT_PILOT);
    const {lab,adapter:a,send}=await setup(t,false);
    for (const duration of [-1,0.2,61,254,255]) await assert.rejects(a.permitJoin(duration));
    await assert.rejects(a.permitJoin(60,0x1111));
    await assert.rejects(a.sendZdo(plug,addr,0x21,Buffer.from([0]),false),/Read-only/);
    for (const [nwk,cluster,ep,data] of [[0,6,1,[1,22,1]],[addr,6,241,[1,22,1]],[addr,8,1,[1,22,1]],
        [addr,6,1,[1,22,3]],[addr,6,1,[1,22,1,0]],[addr,6,1,[9,22,1]],[addr,6,1,[5,22,1,0,0]],
        [addr,6,1,[0,22,2,0,0,16,1]],[addr,0xfcc0,1,[20,95,17,12,2,9,0,32,1]]])
        await assert.rejects(a.unicast(nwk,cluster,1,ep,Buffer.from(data),100,undefined,plug),/Read-only/);
    await assert.rejects(a.sendZclFrameToGroup());
    await assert.rejects(a.sendZclFrameToAll());
    assert.deepEqual(lab.history,[126,2,1,125]);
    await send("on");
    assert.equal(lab.state,1);
    await send("toggle");
    assert.equal(lab.state,0);
    const frame = Zcl.Frame.create(1,0,true,undefined,22,"on",6,{},{});
    await a.sendZclFrameToEndpoint(plug,addr,2,frame,400,true,true);
    assert.equal(lab.state,1);
    await send("off");
    assert.equal(lab.state,0);
    await a.permitJoin(60);
    assert.equal(lab.permit,60);
    await a.permitJoin(0);
    assert.equal(lab.permit,0);
});

test("reject non-loopback, unpinned configuration and wrong PAN before issuing any command", async t=>{
    for (const url of ["ws://example.org:1","ws://127.0.0.1:2/path","ws://127.0.0.1:2@host","/dev/ttyS1"])
        await assert.rejects(create(url),/loopback/);
    const lab = await fixture();
    t.after(()=>lab.close());
    await assert.rejects(create(lab.url,{networkKey:Array(16).fill(1)}),/placeholder/);
    for (const opts of [{channelList:[11]},{panID:5},{extendedPanID:Array(8).fill(0)}]) {
        const a = await create(lab.url,opts);
        await assert.rejects(a.start(),/mismatch/);
    }
    assert.deepEqual(lab.history,[126,126,126]);
});

test("permit bounded router-only window, reject targeted or unsupported operations, close on stop",async t=>{
    const {lab,adapter:a} = await setup(t);
    await assert.rejects(a.permitJoin(255));
    await assert.rejects(a.permitJoin(60,0));
    await assert.rejects(a.sendZdo(plug,addr,0x36,Buffer.from([0,60,1]),true));
    await assert.rejects(a.sendZclFrameToGroup());
    await assert.rejects(a.reset());
    assert.equal(await a.supportsBackup(),false);
    await a.permitJoin(60);
    assert.equal(lab.permit,60);
    await a.stop();
    assert.equal(lab.permit,0);
    assert.deepEqual(lab.history,[126,2,1,52,52]);
});

test("reject delivery error even if application reply arrived first",async t=>{
    const {lab,send} = await setup(t);
    lab.override = ({ws,reply,confirm}) => {
        ws.send(aps(addr,6,1,1,[24,22,1,0,0,0,16,1]));
        reply(1); confirm(17); confirm(18,7);
    };
    await assert.rejects(send(),/18 status 7/);
});

test("a matched read waits for a late APS verdict without replaying the request",async t=>{
    const {adapter:a,lab,send}=await setup(t);
    let status=0;
    lab.override=({ws,reply,confirm})=>{
        ws.send(aps(addr,6,1,1,[24,22,1,0,0,0,16,1]));
        reply(1);
        confirm(17);
        setTimeout(()=>confirm(18,status),120);
    };
    assert.equal((await send("read",60)).data.at(-1),1);
    status=7;
    await assert.rejects(send("read",60),{command:18,status:7,message:/APS ACK timeout.*zcl=matched/});
    assert.equal(lab.history.filter(cmd=>cmd===48).length,2);
    assert.equal(a.pending.size,0);
    assert.equal(a.waiters.size,0);
    assert.equal(a.retired.size,0);
});

test("a matched ZCL response cannot extend a missing handoff or request result",async t=>{
    const {adapter:a,lab,send}=await setup(t);
    for (const missing of ["handoff","result"]) {
        lab.override=({ws,reply,confirm})=>{
            if (missing!=="result") reply(1);
            if (missing!=="handoff") confirm(17);
            ws.send(aps(addr,6,1,1,[24,22,1,0,0,0,16,1]));
        };
        await assert.rejects(send("read",60),{code:"ETIMEDOUT",message:new RegExp("missing="+missing+".*zcl=matched")});
    }
    assert.equal(a.pending.size,0);
    assert.equal(a.retired.size,2);
});

test("the APS deadline starts at handoff and a missing verdict retires the ID",async t=>{
    const {adapter:a,lab,send}=await setup(t);
    let now=0;
    t.mock.method(performance,"now",()=>now);
    t.mock.timers.enable({apis:["setTimeout"]});
    lab.override=({ws,reply,confirm})=>{
        reply(1);
        now=2000;
        t.mock.timers.tick(2000);
        confirm(17);
        ws.send(aps(addr,6,1,1,[24,22,1,0,0,0,16,1]));
    };
    const arrived=once(a,"zclPayload");
    const failure=assert.rejects(send("read",10000),{code:"ETIMEDOUT",message:/missing=aps zcl=matched/});
    await arrived;
    for (const tms of [10000,16999,17000]) {
        const elapsed=tms-now;
        now=tms;
        t.mock.timers.tick(elapsed);
        assert.equal(a.pending.size,now<17000 ? 1 : 0);
    }
    await failure;
    assert.equal(a.retired.size,1);
    assert.equal(a.waiters.size,0);
    t.mock.timers.reset();
});

test("ignore stale, group, wrong endpoint/direction and successful generic replies to read",async t=>{
    const {lab,send} = await setup(t);
    lab.override = ({ws,reply,confirm}) => {
        const data = [24,22,1,0,0,0,16,1];
        const group = aps(addr,6,1,1,data);
        group[7] |= 1;
        for (const frame of [group,aps(addr+1,6,1,1,data),aps(addr,6,2,1,data),aps(addr,6,1,2,data),
            aps(addr,6,1,1,[24,21,...data.slice(2)]),aps(addr,6,1,1,[16,...data.slice(1)]),
            aps(addr,6,1,1,[25,...data.slice(1)]), // same command ID, cluster-specific frame
            aps(addr,6,1,1,[24,22,11,0,0])]) ws.send(frame);
        confirm(17); confirm(18); reply(1);
        ws.send(aps(addr,6,1,1,[24,22,1,0,0,0,16,0]));
    };
    assert.equal((await send()).data.at(-1),0);
});

test("negative default response cannot masquerade as a successful command",async t=>{
    const {lab,send} = await setup(t);
    lab.override = ({ws,reply,confirm}) => {
        reply(1); confirm(17); confirm(18);
        ws.send(aps(addr,6,1,1,[24,22,11,0,0]));
        ws.send(aps(addr,6,1,1,[24,22,11,1,129]));
    };
    await assert.rejects(send("on"),/status 129/);
});

test("ZDO validates returned descriptor address and transaction before accepting",async t=>{
    const {adapter:a,lab} = await setup(t);
    lab.override = ({ws,reply,confirm,data}) => {
        for (const [seq,low,ep] of [[data[0]+1,225,2],[data[0],0,3],[data[0],225,1]]) {
            ws.send(aps(addr,0x8005,0,0,[seq,0,low,50,1,ep]));
        }
        reply(1); confirm(17);
    };
    const result = await a.sendZdo(plug,addr,5,Buffer.from([0,225,50]),false);
    assert.deepEqual(result[1].endpointList,[1]);
});

test("silent sender times out, request IDs wrap without reusing timed out IDs",async t=>{
    const {adapter:a,lab,send} = await setup(t);
    a.nextId=16383;
    lab.override = ()=>{};
    await assert.rejects(send("read",60),{code:"ETIMEDOUT",message:/timeout|timed out/});
    await new Promise(resolve=>setTimeout(resolve,10));
    assert.equal(a.pending.size,0);
    assert.equal(a.waiters.size,0);
    assert(a.retired.has(16383));
    a.nextId=16383;
    lab.override=null;
    await send();
    assert.equal(a.nextId,2);
});

test("normal stop closes admission then completes a WebSocket close handshake", async t=>{
    const {adapter:a,lab} = await setup(t);
    let lost = false;
    a.on("disconnected",()=>{ lost=true; });
    await a.permitJoin(10);
    const closed = once(lab.ws,"close");
    await a.stop();
    assert.equal((await closed)[0],1000);
    assert.equal(lab.permit,0);
    assert.equal(lost,false);
    assert.equal(a.ws.readyState,a.ws.CLOSED);
});

test("disconnect fails outstanding commands without replay",async t=>{
    const {adapter:a,lab,send} = await setup(t);
    const event = once(a,"disconnected");
    lab.override = ({ws})=>ws.terminate();
    await assert.rejects(send(),/disconnected/);
    await event;
    assert.equal(a.pending.size,0);
    assert.equal(a.waiters.size,0);
    assert.equal(lab.history.filter(cmd=>cmd===48).length,1);
});

test("retired bench configuration fails closed even with test writes",async t=>{
    process.env.ZIGGURAT_BENCH_TARGETS=JSON.stringify({plug,rocker:"0x1020304050607081"});
    t.after(()=>{
        delete process.env.ZIGGURAT_BENCH_TARGETS;
        delete process.env.ZIGGURAT_TEST_WRITES;
    });
    for (const value of ["0","1"]) {
        process.env.ZIGGURAT_TEST_WRITES=value;
        await assert.rejects(create("ws://127.0.0.1:9999"),/bench mode was retired/);
    }
});

test("pilot ignores pre-send, wrong endpoint, group and contradictory reports",async t=>{
    process.env.ZIGGURAT_PILOT="1";
    t.after(()=>delete process.env.ZIGGURAT_PILOT);
    const {adapter:a,lab,send}=await setup(t,false);
    let reads=0;
    const endpoint={deviceNetworkAddress:addr,ID:1,getDevice:()=>({type:"EndDevice"}),read:async()=>{reads++;return {onOff:0};}};
    const blocker=Promise.withResolvers();
    const held=a.queue.execute(()=>blocker.promise,addr+":1");
    const op=a.pilotControl(endpoint,"ON",()=>send("on"));
    const arrived=once(a,"zclPayload");
    lab.report(1);
    await arrived;
    lab.override=({ws,reply,confirm})=>{
        const data=[24,44,10,0,0,16,1];
        const group=aps(addr,6,1,1,data);
        group[7]|=1;
        for (const frame of [aps(addr,6,1,1,[...data.slice(0,6),0]),aps(addr,6,2,1,data),
            aps(addr+1,6,1,1,data),aps(addr,6,1,2,data),aps(addr,6,1,1,[16,...data.slice(1)]),group])
            ws.send(frame);
        reply(17);confirm(17);confirm(18);
        ws.send(aps(addr,6,1,1,[24,22,11,1,0]));
    };
    await new Promise(resolve=>setTimeout(resolve,25));
    blocker.resolve();
    await held;
    const result=await op;
    assert.equal(reads,2);
    assert.equal(result.state,"OFF");
    assert(result.queue_ms>=20 && result.command_ms>=result.queue_ms);
    assert.equal(a.controls.size,0);
});

test("pilot overlaps switch channels but preserves each relay's command and read order",async t=>{
    process.env.ZIGGURAT_PILOT="1";
    t.after(()=>delete process.env.ZIGGURAT_PILOT);
    const {adapter:a,lab}=await setup(t,false);
    const sent=[];
    const send=(ep,cmd,seq)=>a.sendZclFrameToEndpoint(plug,addr,ep,cmd==="read" ?
        Zcl.Frame.create(0,0,true,undefined,seq,cmd,6,[{attrId:0}],{}) :
        Zcl.Frame.create(1,0,false,undefined,seq,cmd,6,{},{}),1000,false,false);
    let release;
    lab.override=({ws,reply,confirm,dst,data})=>{
        const [fc,seq,id]=data;
        sent.push([dst,seq]);
        const complete=()=>{
            reply(1);confirm(17);confirm(18);
            ws.send(aps(addr,6,dst,1,fc&1?[24,seq,11,id,0]:[24,seq,1,0,0,0,16,1]));
        };
        if (dst===1 && seq===42) release=complete;
        else complete();
    };
    const left=send(1,"off",42);
    const next=send(1,"on",43);
    const read=send(1,"read",44);
    // Even with the same transaction number, EP2 must not complete EP1.
    try {
        const right=await send(2,"off",42);
        assert.equal(right.endpoint,2);
        assert.deepEqual(sent,[[1,42],[2,42]]);
    } finally {
        release?.();
        await Promise.allSettled([left,next,read]);
    }
    assert.equal((await left).endpoint,1);
    assert.equal((await next).data.at(-2),1);
    assert.equal((await read).data.at(-1),1);
    assert.deepEqual(sent,[[1,42],[2,42],[1,43],[1,44]]);
    assert.equal(a.waiters.size,0);
});

test("rapid clicks supersede verification only, both commands still reach the relay",async t=>{
    process.env.ZIGGURAT_PILOT="1";
    t.after(()=>delete process.env.ZIGGURAT_PILOT);
    const {adapter:a,lab,send}=await setup(t,false);
    const endpoint={deviceNetworkAddress:addr,ID:1,read:()=>assert.fail("unexpected read")};
    lab.reportDelay=30;
    const [first,last]=await Promise.all(["ON","OFF"].map(state=>
        a.pilotControl(endpoint,state,()=>send(state.toLowerCase()))));
    assert.equal(first.superseded,true);
    assert.equal(last.state,"OFF");
    assert.equal(typeof last.report_ms,"number");
    assert.deepEqual(lab.history.filter(x=>typeof x==="string"),["zcl-6-1-1","zcl-6-1-0"]);
    assert.equal(a.controls.size,0);
    await assert.rejects(a.pilotControl(endpoint,"ON",()=>send("onWithRecallGlobalScene")),/Read-only/);
    assert.equal(a.controls.size,0);
});

test("readback retries only a confirmed router read and never repeats a toggle",async t=>{
    process.env.ZIGGURAT_PILOT="1";
    t.after(()=>delete process.env.ZIGGURAT_PILOT);
    const {adapter:a,lab,send}=await setup(t,false);
    for (const [type,confirmed] of [["Router",true],["Router",false],["EndDevice",true]]) {
        const timeouts=[];
        const endpoint={deviceNetworkAddress:addr,ID:1,getDevice:()=>({type}),read:async(_,attrs,options)=>{
            timeouts.push(options.timeout);
            lab.override=({ws,reply,confirm})=>{
                reply(1);confirm(17);
                if (confirmed) confirm(18);
                ws.send(aps(addr,6,1,1,[24,21,1,0,0,0,16,1])); // wrong sequence
            };
            await send("read",timeouts.length===1 && type==="Router" ? 3100 : 80);
            assert.fail("stale response accepted");
        }};
        const start=lab.history.length;
        const op=a.pilotControl(endpoint,"TOGGLE",()=>send("toggle"));
        await assert.rejects(op,confirmed ? /onOffRead expected=cmd=1,dir=1,tsn=22,ep=1->1 delivery=confirmed observed=cmd=1,dir=1,tsn=21/ :
            /onOffRead .*delivery=pending/);
        assert.deepEqual(timeouts,type==="Router" && confirmed?[10000,100]:[10000]);
        assert.deepEqual(lab.history.slice(start).filter(x=>typeof x==="string"),["zcl-6-1-2"]);
        assert.equal(a.controls.size,0);
        assert.equal(a.waiters.size,0);
        lab.override=null;
    }
});

test("pilot answers only recent matching unicast Time reads once",async t=>{
    process.env.ZIGGURAT_PILOT="1";
    t.after(()=>delete process.env.ZIGGURAT_PILOT);
    const {adapter:a,lab}=await setup(t,false);
    const response=Buffer.from([24,67,1,7,0,0,35,1,2,3,4]);
    const send=(data=response,ep=1)=>a.unicast(addr,10,1,ep,data,300,undefined,plug);
    await assert.rejects(send(),/Read-only/);
    const query=async seq=>{
        const arrived=once(a,"zclPayload");
        lab.timeQuery(seq,[7,0]);
        await arrived;
    };
    await query(66);
    await assert.rejects(send(),/Read-only/);
    await query(67);
    await assert.rejects(send(response,2),/Read-only/);
    for(const i of [0,1,2,3,4,5,6]){
        const invalid=Buffer.from(response);invalid[i]^=1;
        await assert.rejects(send(invalid),/Read-only/);
    }
    await send();
    await assert.rejects(send(),/Read-only/);
    await query(67);
    a.timeQueries.get(addr+":1").until=0;
    await assert.rejects(send(),/Read-only/);
    assert.equal(lab.history.filter(x=>x===48).length,1);
});

test("pilot only allows unicast OnOff and Level binds to coordinator EP1 and pinned reporting",async t=>{
    process.env.ZIGGURAT_PILOT="1";
    t.after(()=>delete process.env.ZIGGURAT_PILOT);
    const {adapter:a,lab}=await setup(t,false);
    const {Zdo}=require("zigbee-herdsman");
    const bind=Zdo.Buffalo.buildRequest(true,0x21,plug,1,6,Zdo.UNICAST_BINDING,expected,0,1);
    for (const index of [1,8,9,10,11,12,13,20,21]) {
        const invalid=Buffer.from(bind); invalid[index]^=1;
        await assert.rejects(a.sendZdo(plug,addr,0x21,invalid,false),/Read-only/);
    }
    await assert.rejects(a.sendZdo(plug,addr,0x21,bind,true),/Read-only/);
    await assert.rejects(a.sendZdo(plug,addr,0x22,bind,false),/Read-only/);
    const report=Buffer.from("102a06000000100000e8fd","hex");
    for (const index of [0,2,3,4,5,6,7,8,9,10]) {
        const invalid=Buffer.from(report); invalid[index]^=1;
        await assert.rejects(a.unicast(addr,6,1,1,invalid,200,a.watch(()=>false,200),plug),/Read-only/);
    }
    assert.deepEqual(lab.history,[126,2,1,125]);
    assert.equal((await a.sendZdo(plug,addr,0x21,bind,false))[0],0);
});

test("OnOff reporting distinguishes delivery from ZCL confirmation without assuming success",async t=>{
    const {adapter:a,lab}=await lighting(t);
    const frame=Zcl.Frame.create(0,0,true,undefined,42,"configReport",6,
        [{direction:0,attrId:0,dataType:16,minRepIntval:0,maxRepIntval:65000}],{});
    const send=()=>a.sendZclFrameToEndpoint(plug,addr,1,frame,100,false,false);
    lab.override=()=>{};
    await assert.rejects(send(),/configReport expected=cmd=7,dir=1,tsn=42,ep=1->1 delivery=pending observed=none/);
    for (const [reply,pattern] of [
        [undefined,/delivery=confirmed observed=none/],
        [[24,41,7,0],/delivery=confirmed observed=cmd=7,dir=1,tsn=41/],
        [[16,42,7,0],/observed=cmd=7,dir=0,tsn=42/],
        [[24,42,11,6,0],/observed=cmd=11,dir=1,tsn=42,ep=1->1,for=6,status=0/],
        [[24,42,11,6,129],/Default Response status 129/]
    ]) {
        lab.override=({ws,reply:accept,confirm})=>{
            accept(1);confirm(17);confirm(18);
            if (reply) ws.send(aps(addr,6,1,1,reply));
        };
        await assert.rejects(send(),pattern);
    }
    lab.override=null;
    assert.deepEqual([...(await send()).data],[24,42,7,0]);
    assert.equal(lab.history.filter(cmd=>cmd===48).length,7);
});

test("metering is restricted to the pinned Zbeacon TS011F endpoint and converter records",async t=>{
    const {adapter:a,lab}=await lighting(t);
    const {Device}=require("./node_modules/zigbee-herdsman/dist/controller/model/device.js");
    const device={modelID:"TS011F",manufacturerName:"Zbeacon",networkAddress:addr,
        getEndpoint:id=>id===1?{supportsInputCluster:c=>[0x702,0xb04].includes(c)}:undefined};
    t.mock.method(Device,"byIeeeAddr",id=>id===plug?device:undefined);
    t.mock.method(Device,"byNetworkAddress",nwk=>nwk===addr?device:undefined);
    const {Zdo}=require("zigbee-herdsman");
    const bind=(cluster,ep=1,dest=expected,cmd=0x21)=>{
        const payload=Zdo.Buffalo.buildRequest(true,cmd,plug,ep,cluster,Zdo.UNICAST_BINDING,dest,0,1);
        return a.sendZdo(plug,addr,cmd,payload,false);
    };
    const send=(cluster,hex)=>a.unicast(addr,cluster,1,1,Buffer.from(hex,"hex"),500,
        a.watch(m=>m.clusterID===cluster,500),plug);
    const records=[[0x702,"102a06000000250500100e010100000000"],
        [0xb04,"102a06000505210500100e0500"],[0xb04,"102a06000805210500100e3200"]];
    for (const c of [0x702,0xb04]) {
        assert.equal((await bind(c))[0],0);
        await assert.rejects(bind(c,2),/Read-only/);
        await assert.rejects(bind(c,1,plug),/Read-only/);
        await assert.rejects(bind(c,1,expected,0x22),/Read-only/);
    }
    for (const [c,hex] of records) {
        assert.equal((await send(c,hex)).header.commandIdentifier,7);
        await assert.rejects(send(c,hex.slice(0,-2)+"ff"),/Read-only/);
    }
    for (const attr of ["0006","0106","0406","0506"]) await send(0xb04,"102a00"+attr);
    await assert.rejects(send(0xb04,"102a000206"),/Read-only/);
    await assert.rejects(send(0xb04,"102a06000b05290500100e0a00"),/Read-only/);
    device.networkAddress++;
    await assert.rejects(bind(0xb04),/Read-only/);
    device.networkAddress=addr;
    device.manufacturerName="_TZ3000_okaz9tjs";
    await assert.rejects(bind(0xb04),/Read-only/);
    await assert.rejects(send(...records[0]),/Read-only/);
    assert.equal(lab.history.filter(cmd=>cmd===48).length,9);
});

test("pilot LQI follows a unique parent, expires and excludes foreign, partial and virtual rows",async t=>{
    process.env.ZIGGURAT_PILOT="1";
    t.after(()=>delete process.env.ZIGGURAT_PILOT);
    const {adapter:a}=await setup(t,false);
    const device={ieeeAddr:plug,networkAddress:addr,type:"EndDevice"};
    const base={eui64:plug,nwkAddress:addr,relationship:1,deviceType:2,lqi:47,extendedPanId:network.extendedPanID};
    const sample=(address,fields={},total=1)=>a.recordNeighbors(address,
        {startIndex:0,entryList:[{...base,...fields}],neighborTableEntries:total});
    sample(0,{lqi:255});
    sample(5,{extendedPanId:Array(8).fill(0)});
    sample(6,{relationship:4});
    sample(7,{nwkAddress:addr+1});
    sample(8,{},2);
    assert.equal(a.pilotLinks(device).linkquality,null);
    sample(9);
    assert.equal(a.pilotLinks(device).linkquality,47);
    const last=a.pilotLinks(device).fabric_lqi.parents[0];
    sample(9,{lqi:0},2); // a partial update must not replace the complete table
    assert.deepEqual(a.pilotLinks(device).fabric_lqi.parents,[last]);
    sample(10);
    assert.equal(a.pilotLinks(device).linkquality,null);
    a.neighborTables.get(9).at-=331000;
    assert.equal(a.pilotLinks(device).linkquality,47);
    assert.equal(a.pilotLinks(device).fabric_lqi.stale,false);
    a.recordNeighbors(10,{startIndex:0,entryList:[],neighborTableEntries:0});
    assert.deepEqual(a.pilotLinks(device),{linkquality:null,fabric_lqi:{parents:[{...last,sampled_at:new Date(Date.parse(last.sampled_at)-331000).toISOString()}],stale:true}});
    sample(9,{lqi:0});
    assert.equal(a.pilotLinks(device).linkquality,0);
    assert.equal(a.pilotLinks(device).fabric_lqi.stale,false);
    a.forgetNeighbor(device);
    assert.equal(a.pilotLinks(device).linkquality,null);
    device.type="Router";
    sample(10,{deviceType:1});
    assert.equal(a.pilotLinks(device).linkquality,null);
    sample(0x1111,{deviceType:1,relationship:2,lqi:223});
    assert.equal(a.pilotLinks(device).fabric_lqi.aps[0].at_ap,223);
    assert.equal(a.pilotLinks(device).linkquality,null); // AP reception is not the downlink
    assert.deepEqual(await a.pilotRouters([{networkAddress:0x1111}]),[]);
});

test("managed inventory updates map and LQI without a restart or a fixed AP address",async t=>{
    const lab=await fixture();
    t.after(()=>lab.close());
    process.env.ZIGGURAT_PILOT="1";
    process.env.ZIGGURAT_TEST_WRITES="0";
    t.after(()=>delete process.env.ZIGGURAT_PILOT);
    lab.revision="fixture";
    const first=[33,0,1,2,3,4,5,6,7,9],second=[44,0,2,2,2,2,2,2,2,2];
    lab.inventory=Buffer.from([1,...first]);
    const a=await create(lab.url);
    t.after(()=>a.stop());
    await a.start();
    assert.deepEqual(lab.history,[126,2,1,125]);
    assert.deepEqual([...a.accessPoints],[[33,"0x0907060504030201"]]);
    const device={ieeeAddr:plug,networkAddress:addr,type:"Router"};
    const sample=(source,lqi)=>a.recordNeighbors(source,{startIndex:0,neighborTableEntries:1,
        entryList:[{eui64:plug,nwkAddress:addr,relationship:2,deviceType:1,lqi,extendedPanId:network.extendedPanID}]});
    sample(0x1111,120);
    assert.equal(a.pilotLinks(device).linkquality,null);
    sample(33,82);
    assert.equal(a.pilotLinks(device).fabric_lqi.aps[0].at_ap,82);
    lab.inventory=Buffer.from([1,...first,...second]);
    const nodes=await a.pilotRouters([]);
    assert.deepEqual(nodes.map(({node})=>node.networkAddress),[33,44]);
    assert(nodes.every(({node})=>node.failed.length===0));
    sample(33,82);
    sample(44,144);
    assert.equal(a.pilotLinks(device).linkquality,null);
    lab.inventory=Buffer.from([1,...second,...first]);
    const row=(nwk,id,lqi)=>({nwkAddress:nwk,eui64:id,deviceType:1,relationship:2,lqi,extendedPanId:network.extendedPanID});
    const rows=[row(33,a.accessPoints.get(33),0),row(44,a.accessPoints.get(44),111),
        row(55,"0x5555555555555555",172),row(66,"0x6666666666666666",255)];
    const page=(startIndex,entryList)=>a.recordNeighbors(addr,{startIndex,entryList,neighborTableEntries:4});
    const links=()=>a.pilotLinks(device,{"0x0907060504030201":"North"},
        nwk=>({name:"desk",ieeeAddr:"0x5555555555555555"}));
    page(0,rows.slice(0,2));
    assert.equal(links().linkquality,null);
    page(2,rows.slice(2));
    assert.equal(links().linkquality,111);
    assert.deepEqual(links().fabric_lqi.aps.map(x=>[x.name,x.at_device,x.at_ap]),
        [["North",0,82],["AP 002c",111,144]]);
    assert.deepEqual(links().fabric_lqi.best_peer,{name:"desk",lqi:172});
    assert.ok(Date.parse(links().fabric_lqi.device_sampled_at));
    a.neighborTables.get(addr).at-=331000;
    assert.equal(links().linkquality,null);
    assert.equal(links().fabric_lqi.stale,true);
    assert.deepEqual(links().fabric_lqi.aps.map(a=>a.at_device),[0,111]);
    page(0,rows.slice(0,2));
    assert.equal(links().fabric_lqi.stale,true);
    a.neighborTables.get(addr).at-=300000;
    assert.equal(links().fabric_lqi.best_peer,null);
    assert.equal(links().fabric_lqi.stale,false);
    page(0,[rows[0],{...rows[1],nwkAddress:45},...rows.slice(2)]);
    assert.equal(links().linkquality,0);
    page(0,rows);
    const old=a.accessPoints;
    assert.equal(await a.refreshAccessPoints(),old);
    assert.equal(links().linkquality,111);
    assert.equal((await a.pilotRouters([nodes[0].node])).length,1);
    sample(44,144);
    lab.inventory=Buffer.from([1,44,0,...first.slice(2)]);
    await a.refreshAccessPoints();
    assert.equal(a.pilotLinks(device).linkquality,null); // former owner of address 44
    sample(44,201);
    assert.equal(a.pilotLinks(device).fabric_lqi.aps[0].at_ap,201);
    lab.inventory=Buffer.from([1]);
    assert.deepEqual(await a.pilotRouters([]),[]);
    assert.equal(a.pilotLinks(device).linkquality,null);
});

test("pilot start requires inventory even on the retired Slot 2 revision",async t=>{
    process.env.ZIGGURAT_PILOT="1";
    process.env.ZIGGURAT_TEST_WRITES="0";
    t.after(()=>delete process.env.ZIGGURAT_PILOT);
    const lab=await fixture();
    t.after(()=>lab.close());
    lab.revision="ziggurat/0.1.0+phase3-pilot; POSIX; Dec 13 2026 00:00:00";
    lab.status=2;
    const a=await create(lab.url);
    t.after(()=>a.stop());
    await assert.rejects(a.start(),/status 2/);
    assert.equal(a.accessPoints.size,0);
    assert.deepEqual(lab.history,[126,2,1,125]);
});

test("managed inventory rejects malformed or conflicting records atomically and never downgrades",async t=>{
    const lab=await fixture();
    t.after(()=>lab.close());
    lab.revision="fixture";
    const a=await create(lab.url);
    t.after(()=>a.stop());
    await a.start();
    const good=[2,0,1,1,1,1,1,1,1,1];
    lab.inventory=Buffer.from([1,...good]);
    const before=await a.refreshAccessPoints();
    for (const data of [[],[2],[1,0],[1,...good,...good],[1,...good,2,0,...Array(8).fill(2)],
        [1,...good,3,0,...good.slice(2)],[1,0,0,...good.slice(2)],[1,248,255,...good.slice(2)],
        [1,3,0,...Array(8).fill(0)],[1,3,0,...Array(8).fill(255)],[1,3,0,1,2,3,4,5,6,7,8]]) {
        lab.inventory=Buffer.from(data);
        await assert.rejects(a.refreshAccessPoints(),/Invalid AP/);
        assert.equal(a.accessPoints,before);
    }
    lab.status=2; // UnknownCommand
    await assert.rejects(a.refreshAccessPoints(),/status 2/);
    assert.equal(a.accessPoints,before);
    lab.status=0;
    lab.inventory=Buffer.alloc(1+10*513);
    lab.inventory[0]=1;
    for (let i=0;i<513;++i) {
        lab.inventory.writeUInt16LE(i+1,1+i*10);
        lab.inventory.writeUInt16LE(i+1,3+i*10);
    }
    assert.equal((await a.refreshAccessPoints()).size,513);
});

test("ZB-DL01 only falls back after a matching unsupported command and a valid direct read",async t=>{
    const {adapter:a,lab}=await lighting(t);
    const {setupAttributes}=require("./node_modules/zigbee-herdsman-converters/dist/lib/modernExtend.js");
    process.env.ZIGGURAT_LIGHTING="1";
    t.after(()=>delete process.env.ZIGGURAT_LIGHTING);
    let status=130,reads=0,value=0;
    const ep={ID:1,getInputClusters:()=>[{name:"genOnOff"},{name:"genLevelCtrl"}],
        bind:async()=>{},read:async(c,[key])=>{reads++;return {[key]:value};},
        async configureReporting(c,[entry],options){
            const level=c==="genLevelCtrl";
            const frame=Zcl.Frame.create(0,0,options?.disableDefaultResponse??true,undefined,42,"configReport",level?8:6,
                [{direction:0,attrId:0,dataType:level?32:16,minRepIntval:entry.minimumReportInterval,
                    maxRepIntval:entry.maximumReportInterval,repChange:entry.reportableChange}],{});
            return a.sendZclFrameToEndpoint(plug,addr,1,frame,120,false,false);
        }};
    const device={ieeeAddr:plug,modelID:"ZB-DL01",manufacturerName:"YSRSAI",endpoints:[ep]};
    lab.override=({ws,reply,confirm,cluster,data})=>{
        assert.equal(data[0],device.manufacturerName==="YSRSAI"?0:16);
        reply(1);confirm(17);confirm(18);
        if(status!==null)ws.send(aps(addr,cluster,1,1,[24,42,11,6,status]));
    };
    const configure=(level=false)=>setupAttributes(device,{},level?"genLevelCtrl":"genOnOff",
        [{attribute:level?"currentLevel":"onOff",min:level?5:0,max:65000,change:1}]);
    await configure();value=254;await configure(true);assert.equal(reads,2);
    value=255;await assert.rejects(configure(true),/status 130/);
    status=129;await assert.rejects(configure(),/status 129/);
    status=null;await assert.rejects(configure(),/timeout/);
    device.manufacturerName="Other";status=130;
    await assert.rejects(configure(),/status 130/);
    assert.equal(reads,3);
});

test("ingress requires negotiation, fixed metadata and a valid AP, kind and timestamp",async()=>{
    const a=await create("ws://127.0.0.1:9999");
    a.hello=a.ready=true;
    a.identity=expected;
    const logged=[];
    a.on("fabricIngress",e=>logged.push(e));
    const frame=Buffer.alloc(34);
    frame.set([0x15,3,0,1,2,3,4,5,6,7,9]);
    frame.writeUInt16LE(addr,11);
    frame.writeBigUInt64LE(BigInt(plug),13);
    frame.set([9,3,2,6,0],21);
    frame.writeBigUInt64LE(1001n,26);
    assert.throws(()=>a.receive(frame));
    a.ingressEnabled=true;
    assert.throws(()=>a.receive(frame.subarray(0,33)));
    assert.throws(()=>a.receive(Buffer.concat([frame,Buffer.from([0])])));
    assert.throws(()=>a.receive(Buffer.from(frame).fill(0,3,11)));
    assert.throws(()=>a.receive(Buffer.from(frame).fill(255,22,23)));
    assert.throws(()=>a.receive(Buffer.from(frame).fill(255,26)));
    a.receive(frame);
    assert.deepEqual(logged,[{ap:"0x0907060504030201",address:addr,source:plug,sequence:9,kind:"read_response",
        endpoint:2,clusterID:6,observedAt:"1970-01-01T00:00:01.001Z"}]);
});

async function zclClient(t) {
    const lab=await fixture();
    t.after(()=>lab.close());
    lab.revision=fabric;
    lab.zcl=true;
    process.env.ZIGGURAT_TEST_WRITES="0";
    process.env.ZIGGURAT_ZCL="1";
    t.after(()=>delete process.env.ZIGGURAT_ZCL);
    const adapter=await create(lab.url);
    t.after(()=>adapter.stop());
    await adapter.start();
    return {lab,adapter};
}

test("general ZCL requires a compatible server and exclusive policy",async t=>{
    const {lab,adapter:a}=await zclClient(t);
    assert.equal(a.zclEnabled,true);
    await assert.rejects(a.permitJoin(61));
    lab.channel=20;
    await assert.rejects((await create(lab.url)).start(),/mismatch/);
    const another=await create(lab.url,{channelList:[20]});
    await another.start();
    await another.stop();
    lab.channel=27;
    await assert.rejects((await create(lab.url,{channelList:[27]})).start(),/mismatch/);
    lab.zcl=false;
    await assert.rejects((await create(lab.url)).start(),/did not enable/);
    for (const name of ["ZIGGURAT_PILOT","ZIGGURAT_LIGHTING","ZIGGURAT_TEST_WRITES"]) {
        process.env[name]="1";
        try { await assert.rejects(create(lab.url),/Conflicting/); }
        finally { delete process.env[name]; }
    }
});

test("manufacturer write preserves bytes and matches profile, manufacturer, endpoints and TSN",async t=>{
    const {lab,adapter:a}=await zclClient(t);
    const frame=Zcl.Frame.create(0,0,true,0x115f,72,"write",6,[{attrId:0x8001,dataType:32,attrData:7}],{});
    lab.override=({ws,reply,confirm,cluster,src,dst,profile,data})=>{
        assert.deepEqual([cluster,src,dst,profile],[6,3,2,0xc05e]);
        assert.deepEqual([...data],[20,95,17,72,2,1,128,32,7]);
        const response=[28,95,17,72,4,0];
        for(const wrong of [aps(addr,6,2,3,[28,96,17,72,4,1],profile),
            aps(addr,6,2,3,[28,95,17,72,4,1]),aps(addr,6,2,1,response,profile),
            aps(addr,6,2,3,[28,95,17,73,4,1],profile)]) ws.send(wrong);
        reply(1);confirm(17);confirm(18);
        ws.send(aps(addr,6,2,3,response,profile));
    };
    const response=await a.sendZclFrameToEndpoint(plug,addr,2,frame,500,false,true,3,0xc05e);
    assert.deepEqual([...response.data],[28,95,17,72,4,0]);
    assert.equal(response.destinationEndpoint,3);
    assert.equal(a.waiters.size,0);
});

test("general ZCL sends covers, vendor commands and replies without opening management operations",async t=>{
    const {lab,adapter:a}=await zclClient(t);
    const cover=Zcl.Frame.create(1,0,true,undefined,37,"goToLiftPercentage",0x102,{percentageliftvalue:63},{});
    const send=(id,nwk,ep,src=1,profile=260)=>a.sendZclFrameToEndpoint(id,nwk,ep,cover,400,true,true,src,profile);
    for (const args of [[expected,addr,1],[plug,0,1],[plug,0x1111,1],["0x0101010101010101",addr,1],
        [plug,addr,0],[plug,addr,1,0],[plug,addr,1,1,0],[plug,addr,1,1,65536]]) await assert.rejects(send(...args));
    for(const cluster of [0x36,0x38,0x39,0x41]) await assert.rejects(a.sendZdo(plug,addr,cluster,Buffer.from([0]),true));
    await assert.rejects(a.unicast(addr,0xfc01,1,1,Buffer.from([5,1,2]),200,null,plug));
    assert.deepEqual(lab.history,[126,2,1,125]);
    const packets=[];
    lab.override=({reply,confirm,data,cluster})=>{
        packets.push([cluster,...data]);
        reply(1);confirm(17);confirm(18);
    };
    await send(plug,addr,2);
    const vendor=Zcl.Frame.create(1,0,true,0x115f,45,{ID:123,name:"vendor",parameters:[]},
        {ID:0xfc01,name:"custom"}, {}, {});
    await a.sendZclFrameToEndpoint(plug,addr,1,vendor,400,true,true);
    const response=Zcl.Frame.create(0,1,true,undefined,9,"defaultRsp",0x102,{cmdId:5,statusCode:0},{});
    await a.sendZclFrameToEndpoint(plug,addr,1,response,400,true,true);
    assert.deepEqual(packets,[[0x102,17,37,5,63],[0xfc01,21,95,17,45,123],[0x102,24,9,11,5,0]]);
});

test("ZCL multicast preserves addressing and requires a terminal confirmation",async t=>{
    const {lab,adapter:a}=await zclClient(t);
    const frame=Zcl.Frame.create(1,0,true,undefined,22,"toggle",6,{},{});
    await a.sendZclFrameToGroup(45,frame);
    assert.deepEqual(lab.group,{id:45,cluster:6,data:frame.toBuffer()});
    for (const target of [0,addr,0xfffe,0xfff8]) await assert.rejects(a.sendZclFrameToAll(1,frame,1,target));
    await assert.rejects(a.sendZclFrameToGroup(0,frame));
    await assert.rejects(a.sendZclFrameToGroup(45,frame,1,0));
    lab.delayGroup=true;
    const sent=a.sendZclFrameToAll(255,frame,2,0xfffd,0xc05e);
    for (let i=0;!lab.broadcast && i<30;i++) await new Promise(resolve=>setTimeout(resolve,5));
    assert.deepEqual(lab.broadcast,{id:0xfffd,profile:0xc05e,cluster:6,src:2,dst:255,data:frame.toBuffer()});
    lab.confirmGroup(8);
    await assert.rejects(sent,/19 status 8/);
    assert.equal(lab.history.filter(cmd=>cmd===49).length,1);
    const group=aps(addr,6,2,0,[17,22,2]);
    group[7]=1;
    group.writeUInt16LE(45,8);
    const received=once(a,"zclPayload");
    lab.ws.send(group);
    assert.equal((await received)[0].groupID,45);
});

test("ZDO binds arbitrary clusters to groups and scopes leave and address lookup to one device",async t=>{
    const {lab,adapter:a}=await zclClient(t);
    const {Zdo}=require("zigbee-herdsman");
    for (const cluster of [0x21,0x22]) {
        const data=Zdo.Buffalo.buildRequest(true,cluster,plug,2,0x402,Zdo.MULTICAST_BINDING,expected,45,0);
        assert.equal((await a.sendZdo(plug,addr,cluster,data,false))[0],0);
        await assert.rejects(a.sendZdo(expected,addr,cluster,data,false));
    }
    const lookup=Zdo.Buffalo.buildRequest(true,0,plug,false,0);
    await a.sendZdo(plug,0xfffd,0,lookup,true);
    assert.equal(lab.broadcast.profile,0);
    assert.deepEqual(lab.broadcast.data.subarray(1),lookup.subarray(1));
    const leave=Zdo.Buffalo.buildRequest(true,0x34,plug,0);
    await assert.rejects(a.sendZdo(plug,0x1111,0x34,leave,false));
    await assert.rejects(a.sendZdo(plug,addr,0x34,Zdo.Buffalo.buildRequest(true,0x34,expected,0),false));
    lab.override=({ws,reply,confirm,data})=>{
        ws.send(aps(addr,0x8034,0,0,[data[0],0]));
        reply(1);confirm(17);
    };
    assert.equal((await a.sendZdo(plug,addr,0x34,leave,false))[0],0);
});

test("OTA notify failure cancels the Herdsman waiter without resolving an empty frame",async t=>{
    const {Device}=require("./node_modules/zigbee-herdsman/dist/controller/model/device.js");
    const {adapter}=await setup(t);
    const previous=Device.adapter;
    Device.injectAdapter(adapter);
    t.after(()=>Device.injectAdapter(previous));
    const dev=new Device(1,"Router",plug,addr,0,[]);
    const ep={ID:1,async commandResponse(){
        assert.equal(adapter.waiters.size,1);
        throw Error("notify failed");
    }};
    await assert.rejects(dev.checkOta({},undefined,{},ep),/didn't respond to OTA/);
    assert.equal(adapter.waiters.size,0);
    await new Promise(resolve=>setImmediate(resolve));
});

test("Time read responses wait for the sleepy APS verdict and still reject failed delivery",async t=>{
    const {adapter:a,lab}=await setup(t);
    const frame=Zcl.Frame.create(0,1,true,undefined,88,"readRsp",10,
        [{attrId:0,status:0,dataType:0xe2,attrData:100}],{});
    const send=()=>a.sendZclFrameToEndpoint(plug,addr,1,frame,25,false,true);
    let status=0;
    lab.override=({reply,confirm})=>{
        reply(17);confirm(17);
        setTimeout(()=>confirm(18,status),60);
    };
    await send();
    status=7;
    await assert.rejects(send(),{command:0x12,status:7,message:/APS ACK timeout/});
    assert.equal(a.pending.size,0);
    assert.equal(a.retired.size,0);
});
