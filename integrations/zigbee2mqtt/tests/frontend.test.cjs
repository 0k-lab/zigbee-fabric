// Smoke-test the same frontend with a loopback-only coordinator and broker.
"use strict";
const assert=require("node:assert/strict");
const fs=require("node:fs"), os=require("node:os"), net=require("node:net"), path=require("node:path");
const {once}=require("node:events");
const {execFileSync,spawn}=require("node:child_process");
const {test}=require("node:test");
const ws=require("ws");
const {fixture,network,expected,plug,fabric,aps}=require("./fixture.cjs");

for (const model of ["plug","Aqara","ZB-DL01","multiple APs","5110.40","ZCL"]) test("TLS UI, permit and lighting: "+model, {timeout:30000},async t=>{
    const rocker=model==="Aqara";
    const dir=fs.mkdtempSync(path.join(os.tmpdir(),"pilot-"));
    const lab=await fixture();
    if (model==="multiple APs") lab.inventory=Buffer.from([...lab.inventory,34,34,...Array(8).fill(2)]);
    lab.rocker=rocker;
    lab.dimmer=model==="ZB-DL01" || model==="multiple APs";
    lab.zcl=model==="ZCL";
    if (model==="5110.40" || lab.zcl) lab.color={mode:1,3:0x4000,4:0x8000,7:300,0x400a:24,0x400b:160,0x400c:450};
    if (model==="multiple APs" || lab.color) lab.revision=fabric;
    const broker=await require("aedes").Aedes.createBroker();const server=net.createServer(broker.handle);
    const discovery=[];
    broker.on("publish",(packet,client)=>{
        if (client && packet.topic.startsWith("slot2_ha/") && packet.topic.endsWith("/config") && packet.payload.length)
            discovery.push({topic:packet.topic,retained:packet.retain,record:JSON.parse(packet.payload)});
    });
    const tmp=net.createServer();
    let child,good,bad;
    t.after(async()=>{
        good?.terminate();
        bad?.terminate();
        if (child?.exitCode===null) {
            child.kill("SIGTERM");
            await once(child,"exit");
        }
        server.close();broker.close();lab.close();
        fs.rmSync(dir,{recursive:true,force:true});
    });
    server.listen(0,"127.0.0.1");await once(server,"listening");
    tmp.listen(0,"127.0.0.1");await once(tmp,"listening");
    const port=tmp.address().port;
    tmp.close();
    const key=dir+"/x.key",cert=dir+"/x.crt";
    execFileSync("openssl",["req","-x509","-newkey","ec","-pkeyopt","ec_paramgen_curve:prime256v1","-nodes",
        "-days","1","-subj","/CN=localhost","-addext","subjectAltName=IP:127.0.0.1","-keyout",key,"-out",cert],{stdio:"ignore"});
    const ca=fs.readFileSync(cert);
    const cfg={
        version:5, mqtt:{base_topic:"slot2",user:"pilot"}, serial:{adapter:lab.revision===fabric?"fabric":"ziggurat"},
        frontend:{enabled:true}, homeassistant:{enabled:false},
        advanced:{channel:25,network_key:Array(16).fill(0),last_seen:"ISO_8601",log_output:["console"]},
    };
    cfg.mqtt.server="mqtt://127.0.0.1:"+server.address().port;
    if(lab.color) cfg.homeassistant={enabled:true,discovery_topic:"slot2_ha",status_topic:"slot2_ha/status"};
    cfg.mqtt.password="fake";
    Object.assign(cfg.frontend,{host:"127.0.0.1",port,ssl_key:key,ssl_cert:cert,auth_token:"test"});
    cfg.serial.port=lab.url;
    cfg.advanced.pan_id=network.panID;
    cfg.advanced.ext_pan_id=network.extendedPanID;
    fs.writeFileSync(dir+"/configuration.yaml",JSON.stringify(cfg));
    child=spawn(process.execPath,["node_modules/zigbee2mqtt/index.js"],{env:{
        ZIGGURAT_AP_NAMES:JSON.stringify({"0x0101010101010101":"North"}),
        ...(lab.zcl ? {TZ:"Etc/GMT-2"} : {}), // Fixed UTC+2 for the Time reply.
        HOME:dir,PATH:path.dirname(process.execPath),ZIGBEE2MQTT_DATA:dir,ZIGGURAT_EXPECTED_IEEE:expected,ZIGGURAT_TEST_WRITES:"0",
        [lab.zcl?"ZIGGURAT_ZCL":lab.color?"ZIGGURAT_LIGHTING":"ZIGGURAT_PILOT"]:"1"
    },stdio:"ignore"});
    let html;
    for (let i=0;i<100 && !html;i++){
        await new Promise(resolve=>setTimeout(resolve,100));
        assert.equal(child.exitCode,null);
        html=await new Promise(resolve=>require("node:https").get({host:"127.0.0.1",port,ca},r=>{
            let data="";r.on("data",c=>{data+=c;});r.on("end",()=>resolve(data));
        }).on("error",()=>resolve("")));
    }
    assert.match(html,/<html/i);
    bad=new ws("wss://127.0.0.1:"+port+"/api",{ca});
    assert.equal((await once(bad,"close"))[0],4401);
    good=new ws("wss://127.0.0.1:"+port+"/api?token=test",{ca});
    const info=await new Promise(resolve=>good.on("message",b=>{
        const m=JSON.parse(b);
        if (m.topic==="bridge/info") resolve(m.payload);
    }));
    assert.equal(info.permit_join,false);
    assert.equal(info.coordinator.ieee_address,expected);
    assert.equal(info.network.channel,25);
    const seen=[];
    good.on("message",b=>seen.push(JSON.parse(b)));
    const wait=async (topic,match)=>{
        for(let i=0;i<150;i++){
            if(seen.some(m=>m.topic===topic && match(m.payload))) return;
            await new Promise(resolve=>setTimeout(resolve,30));
        }
        throw Error("Missing "+topic+" "+JSON.stringify(seen.filter(m=>m.topic==="bridge/logging").slice(-5))+" "+lab.history.slice(-12));
    };
    for (const [time,expectedTime] of [[254,60],[0,0],[12,12],[0,0]]) {
        const result=new Promise(resolve=>{
            const listener=b=>{
                const m=JSON.parse(b);
                if (m.topic!=="bridge/response/permit_join") return;
                good.off("message",listener);
                resolve(m.payload);
            };
            good.on("message",listener);
        });
        good.send(JSON.stringify({topic:"bridge/request/permit_join",payload:{time}}));
        const reply=await result;
        assert.equal(reply.status,"ok");
        assert.equal(reply.data.time,expectedTime);
        assert.equal(lab.permit,expectedTime);
        if (time===254) {
            lab.join();
            await wait("bridge/devices",devices=>devices.some(d=>d.ieee_address===plug && d.interview_completed && d.supported));
        }
    }
    const timeReply=async (seq,attrs,len)=>{
        const before=lab.history.length;
        lab.timeResponse=undefined;
        lab.timeQuery(seq,attrs);
        for(let i=0;!lab.timeResponse && i<60;i++) await new Promise(resolve=>setTimeout(resolve,20));
        assert.equal(lab.timeResponse?.length,len);
        assert.equal(lab.timeResponse[1],seq);
        assert.equal(lab.history.slice(before).filter(x=>x==="zcl-10-0-1").length,1);
        return lab.timeResponse;
    };
    const stateKey=rocker?"state_right":"state";
    if (lab.color) {
        await wait("bridge/logging",x=>x.message.includes("Successfully configured"));
        const light=()=>discovery.find(x=>x.topic.startsWith("slot2_ha/light/") &&
            x.record.command_topic==="slot2/"+plug+"/set" && x.record.state_topic==="slot2/"+plug);
        for(let i=0;!light() && i<100;i++) await new Promise(resolve=>setTimeout(resolve,25));
        assert.equal(light()?.retained,true,JSON.stringify(discovery.map(x=>[x.topic,x.record.command_topic])));
        for (const id of [6,8,0x300]) assert(lab.history.includes("zcl-"+id+"-0-6"));
        assert(lab.history.filter(x=>String(x).endsWith("-33")).length>=3);
        const send=(topic,payload)=>good.send(JSON.stringify({topic,payload}));
        for (const [key,value,cmd,match] of [
            ["brightness",87,"zcl-8-1-4",x=>x.brightness===87],
            ["color_temp",345,"zcl-768-1-10",x=>x.color_temp===345],
            ["color",{x:0.32,y:0.42},"zcl-768-1-7",x=>x.color?.x===0.32 && x.color?.y===0.42],
        ]) {
            seen.length=0;
            send(plug+"/set",{[key]:value});
            send(plug+"/get",{[key]:""});
            await wait(plug,match);
            assert(lab.history.includes(cmd));
        }
        send("bridge/request/group/add",{friendly_name:"lights",id:45});
        await wait("bridge/response/group/add",x=>x.status==="ok");
        const member={group:"lights",device:plug,skip_disable_reporting:true};
        send("bridge/request/group/members/add",member);
        await wait("bridge/response/group/members/add",x=>x.status==="ok");
        seen.length=0;
        send("lights/set",{brightness:72});
        for (let i=0;!lab.group && i<100;i++) await new Promise(resolve=>setTimeout(resolve,25));
        assert.equal(lab.group?.id,45);
        assert.equal(lab.group.cluster,8);
        assert.deepEqual([...lab.group.data.subarray(2,4)],[4,72]);
        if (lab.zcl) {
            // The stock converter emits a relative command outside the lighting policy.
            send("lights/set",{brightness_step:20});
            for (let i=0;lab.group.data[2]===4 && i<100;i++) await new Promise(resolve=>setTimeout(resolve,25));
            assert.equal(lab.group.cluster,8);
            assert.equal(lab.group.data[2],2);
            assert.equal(lab.group.data[4],20);

            // E1-style Time read. The fixture also checks APS ACK and extended timeout flags.
            const utc=()=>Math.round((Date.now()-Date.UTC(2000,0,1))/1000);
            const start=utc();
            const reply=await timeReply(67,[2,0,0,0],19);
            assert.deepEqual([...reply.subarray(0,7)],[0x18,67,1,2,0,0,0x2b]);
            assert.equal(reply.readInt32LE(7),7200);
            assert.deepEqual([...reply.subarray(11,15)],[0,0,0,0xe2]);
            const time=reply.readUInt32LE(15);
            assert(time>=start && time<=utc());
        }
        send("bridge/request/group/members/remove",member);
        await wait("bridge/response/group/members/remove",x=>x.status==="ok");
        assert(!seen.some(m=>[plug,"lights"].includes(m.topic) && m.payload.brightness===72));
        return;
    }
    if (lab.dimmer) {
        await wait("bridge/logging",x=>x.message.includes("Successfully configured"));
        assert.equal(lab.history.filter(x=>String(x).endsWith("-33")).length,2);
        for (const cluster of [6,8]) assert(lab.history.includes("zcl-"+cluster+"-0-6"));
        if (model==="ZB-DL01") {
            // Lose only the first Read Attributes response after a confirmed Off.
            const packets=[];
            lab.override=({ws,reply,confirm,nwk,cluster,src,dst,data})=>{
                const [fc,seq,cmd]=data;
                assert.equal(cluster,6);
                packets.push([fc&3,cmd,seq]);
                reply(1);confirm(17);confirm(18);
                if (fc&1) ws.send(aps(nwk,cluster,dst,src,[24,seq,11,cmd,0]));
                else if (packets.length===3) ws.send(aps(nwk,cluster,dst,src,[24,seq,1,0,0,0,16,0]));
            };
            seen.length=0;
            good.send(JSON.stringify({topic:plug+"/set",payload:{state:"OFF"}}));
            await wait("bridge/logging",x=>x.message.includes("read_retry=1") && x.message.endsWith("state=OFF"));
            await wait(plug,x=>x.state==="OFF");
            assert.deepEqual(packets.map(p=>p.slice(0,2)),[[1,0],[0,0],[0,0]]);
            assert.notEqual(packets[1][2],packets[2][2]);
            lab.override=null;
        }
        good.send(JSON.stringify({topic:"bridge/request/networkmap",payload:{type:"raw",routes:model==="multiple APs"}}));
        await wait("bridge/response/networkmap",x=>x.status==="ok");
        const map=seen.find(m=>m.topic==="bridge/response/networkmap").payload.data.value;
        const hub=map.nodes.find(n=>n.networkAddress===0x1111);
        if (model==="multiple APs") {
            const other=map.nodes.find(n=>n.networkAddress===0x2222);
            assert.equal(other.ieeeAddr,"0x0202020202020202");
            assert.notEqual(other.friendlyName,hub.friendlyName);
            assert.deepEqual(map.fabric.aps,{[hub.ieeeAddr]:"North",[other.ieeeAddr]:"AP 2222"});
            assert.deepEqual(map.fabric.routes,[
                {from:expected,to:other.ieeeAddr,destination:plug},
                {from:other.ieeeAddr,to:plug,destination:plug}
            ]);
            assert(lab.history.includes("zdo-8738-50"));
            assert.deepEqual(map.fabric.unsupported,[plug]);
            assert.equal(lab.history.filter(x=>x==="zdo-13025-50").length,1);
            assert.deepEqual(other.failed,[]);
            assert(lab.history.includes("zdo-8738-49"));
        } else assert.equal(hub.friendlyName,"AP 0x0101010101010101 · Ethernet");
        assert(map.links.some(l=>l.source.ieeeAddr===hub.ieeeAddr && l.target.ieeeAddr===expected));
        assert(map.links.some(l=>l.source.ieeeAddr===plug && l.target.ieeeAddr===hub.ieeeAddr));
        await wait(plug,x=>x.linkquality===101 && x.fabric_lqi?.aps[0].at_ap===137);
        const links=seen.find(m=>m.topic===plug&&m.payload.linkquality===101&&m.payload.fabric_lqi.aps[0].at_ap===137).payload.fabric_lqi;
        assert.ok(Date.parse(links.device_sampled_at));
        assert.deepEqual(links.aps.map(a=>a.name),model==="multiple APs"?["North","AP 2222"]:["North"]);
        assert.deepEqual(links.aps.map(a=>a.at_device),model==="multiple APs"?[101,0]:[101]);
        if (model==="multiple APs") {
            // Keep the old coordinator neighbor row in the fixture. Its AP
            // has been removed and must not survive as a dangling edge.
            lab.inventory=Buffer.from([1,34,34,...Array(8).fill(2)]);
            seen.length=0;
            good.send(JSON.stringify({topic:"bridge/request/networkmap",payload:{type:"raw",routes:false}}));
            await wait("bridge/response/networkmap",x=>x.status==="ok");
            const fresh=seen.find(m=>m.topic==="bridge/response/networkmap").payload.data.value;
            assert(!("routes" in fresh.fabric));
            assert.deepEqual(Object.keys(fresh.fabric.aps),["0x0202020202020202"]);
            assert(!fresh.nodes.some(n=>n.ieeeAddr===hub.ieeeAddr));
            assert(!fresh.links.some(l=>l.source.ieeeAddr===hub.ieeeAddr || l.target.ieeeAddr===hub.ieeeAddr));
            assert(fresh.nodes.some(n=>n.networkAddress===0x2222));
        }
        return;
    }
    // Switch reports after its command response, plug may report before it.
    lab.reportDelay=rocker?75:0;
    for (const command of ["ON","OFF"]) {
        seen.length=0;
        const start=lab.history.length;
        good.send(JSON.stringify({topic:plug+"/set",payload:{[stateKey]:command}}));
        await wait("bridge/logging",x=>/command_ms=\d+ queue_ms=\d+ report_ms=\d+/.test(x.message) && x.message.endsWith("state="+command));
        await wait(plug,x=>x[stateKey]===command);
        assert.deepEqual(lab.history.slice(start).filter(x=>String(x).startsWith("zcl-6-")),
            ["zcl-6-1-"+Number(command==="ON")]);
    }
    delete lab.reportDelay;
    for (const [command,actual] of [["ON","ON"],["OFF","OFF"],["TOGGLE","ON"],["OFF","ON"]]) {
        lab.stuck=command==="OFF" && actual==="ON";
        seen.length=0;
        const start=lab.history.length;
        good.send(JSON.stringify({topic:plug+"/set",payload:{[stateKey]:command}}));
        await wait("bridge/logging",x=>x.message.includes("command_ms=") && x.message.includes("readback_ms=") && x.message.endsWith("state="+actual));
        await wait(plug,x=>x[stateKey]===actual);
        assert.equal(lab.lastEndpoint,rocker?2:1);
        assert.deepEqual(lab.history.slice(start).filter(x=>String(x).startsWith("zcl-6-")),
            ["zcl-6-1-"+["OFF","ON","TOGGLE"].indexOf(command),"zcl-6-0-0",...(lab.stuck?["zcl-6-0-0"]:[])]);
        if (lab.stuck) {
            await wait("bridge/logging",x=>x.message.includes("differs from command"));
            assert(!seen.some(m=>m.topic===plug && m.payload[stateKey]==="OFF"));
        }
    }
    // Simulate an LED driver returning the previous state once after OFF.
    lab.stuck=false;
    lab.fade=true;
    seen.length=0;
    const before=lab.history.length;
    good.send(JSON.stringify({topic:plug+"/set",payload:{[stateKey]:"OFF"}}));
    await wait("bridge/logging",x=>x.message.includes("first_state=ON") && x.message.endsWith("state=OFF"));
    await wait(plug,x=>x[stateKey]==="OFF");
    assert(!seen.some(m=>m.topic===plug && m.payload[stateKey]==="ON"));
    assert.deepEqual(lab.history.slice(before).filter(x=>String(x).startsWith("zcl-6-")),
        ["zcl-6-1-0","zcl-6-0-0","zcl-6-0-0"]);
    if (!rocker) {
        await timeReply(65,[0,0,2,0],19);
        await timeReply(66,[7,0],11);
    }
});

function stagedAsset(file) {
    const source=fs.readFileSync(file,"utf8");
    assert.equal(require("node:zlib").brotliDecompressSync(fs.readFileSync(file+".br")).toString(),source);
    if (file.endsWith(".js")) execFileSync(process.execPath,["--input-type=module","--check"],{input:source});
    return source;
}

test("WindFront activity ignores only the managed LQI overlay",()=>{
    const source=stagedAsset("node_modules/zigbee2mqtt-windfront/dist/assets/index-CZ6p8p5_.js");
    // Exercise the pinned store's actual state diff, shared by Home and Activity.
    const helpers=source.slice(source.indexOf('vee="∅"'),source.indexOf(",fL=(r,a,n)=>"));
    const diff=require("node:vm").runInNewContext("const "+helpers+"; mee");
    const before={state:"OFF",linkquality:0,fabric_lqi:{aps:[{at_device:0}]}};
    const after={...before,linkquality:51,fabric_lqi:{aps:[{at_device:51}]}};
    assert.equal(diff(before,after).length,0);
    assert.equal(diff(after,{...after,linkquality:null,fabric_lqi:{aps:[]}}).length,0);
    assert.deepEqual([...diff(before,{...after,state:"ON"})],["state: OFF → ON"]);
    assert.deepEqual([...diff({linkquality:0},{linkquality:51})],["linkquality: 0 → 51"]);
});

test("WindFront badges distinguish zero, missing, mesh and parent in both encodings",()=>{
    const dir="node_modules/zigbee2mqtt-windfront/dist/assets/";
    const files=fs.readdirSync(dir).filter(name=>/^(HomePage|DeviceCard)-.*\.js$/.test(name));
    assert.equal(files.length,2);
    for (const name of files) {
        const source=stagedAsset(dir+name);
        const badge=require("node:vm").runInNewContext("("+source.slice(source.lastIndexOf("function fabricBadge("))+")");
        const react={jsx:(_,props)=>props.value,jsxs:(_,props)=>props.children.join(" ")};
        const show=(linkquality,fabric_lqi)=>badge(react,"Lqi",{linkquality,fabric_lqi},"LQI");
        const aps=[{name:"East",at_device:0},{name:"West",at_device:null}];
        assert.equal(show(0,{aps}).children.join(", "),"East 0, West —");
        const mesh=show(null,{aps:[],best_peer:{name:"hall",lqi:84}});
        assert.equal(mesh.children.join(""),"Mesh 84");
        assert.match(mesh["data-tip"],/hall 84/);
        assert.match(show(0,{parents:[{name:"East",sampled_at:new Date().toISOString()}]})["data-tip"],/at East/);
        assert.equal(show(null,{parents:[]}).children,"—");
        assert.equal(show(null,{aps,stale:true,best_peer:{name:"hall",lqi:84}}).children,"Stale · East 0 · West —");
        assert.equal(show(null,{aps:[],stale:true,best_peer:{name:"hall",lqi:84}}).children,"Stale · Mesh 84");
        const stale=show(null,{stale:true,parents:[{name:"East",lqi:0,sampled_at:new Date().toISOString()}]});
        assert.equal(stale.children,"Stale · 0");
        assert.match(stale["aria-label"],/Stale · LQI at East/);
        assert.equal(show(102,undefined).children,102);
    }
});

test("WindFront separates Ethernet, directional LQI and active hops without guessing paths",()=>{
    const src=stagedAsset("node_modules/zigbee2mqtt-windfront/dist/assets/RawNetworkMap-CxakDboU.js");
    const view=require("node:vm").runInNewContext(src.slice(src.lastIndexOf("function fabricView("))+"; fabricView");
    const nodes=["host","north","south","router","lamp","plug"].map((ieeeAddr,i)=>({
        ieeeAddr,friendlyName:ieeeAddr,type:i===0?"Coordinator":"Router"
    }));
    const link=(a,b,lqi)=>({source:nodes[a],target:nodes[b],lqi});
    const map={nodes,links:[link(0,1,255),link(2,1,255),link(1,3,0),link(3,1,255),link(2,3,85),link(2,5,190)],
        fabric:{aps:{north:"North",south:"South"},routes:[
            {from:"host",to:"north",destination:"router"},
            {from:"host",to:"north",destination:"lamp"},
            {from:"south",to:"plug",destination:"lamp"}
        ]}};
    const project=(filters={},stale=false)=>view(map,{plug:{state:"offline"}},{fresh:true,...filters},stale);
    const draw=v=>v.graph(v.nodes.map(n=>({id:n.ieeeAddr,label:n.friendlyName})),v.links);
    const [vertices,edges]=draw(project());
    assert.equal(vertices[1].label,"North");
    assert.equal(vertices[5].label,"plug · offline");
    assert.equal(vertices[1].fill,"#06b6d4");
    assert.equal(vertices[5].fill,"#8793a3");
    assert.deepEqual(Array.from(edges,e=>e.label??e.lqi),["Ethernet","Ethernet",0,85]);
    assert.deepEqual(project({min:50}).links.map(l=>l.lqi),[85]);
    assert.equal(project({},true).links.length,0);
    assert.equal(project({fresh:false},true).links.length,3);
    const history=project({fresh:false}).graph([], [{source:"south",target:"plug",label:"190"}])[1];
    assert.equal(history.at(-1).fill,"#8793a3");
    assert.equal(history.at(-1).label,"stale · 190");
    const [,routes]=draw(project({routes:true,min:250}));
    assert.equal(routes.length,1);
    assert.deepEqual([routes[0].source,routes[0].target,routes[0].count],["host","north",2]);
    assert.equal(draw(project({routes:true,destination:"lamp"}))[1][0].count,1);
    assert.equal(draw(project({routes:true,destination:"plug"}))[1].length,0);
    assert.equal(draw(project({routes:true},true))[1].length,0);
    assert.equal(nodes[1].friendlyName,"north");
});

test("WindFront maps each router's AP readings independently of AP order",()=>{
    const src=stagedAsset("node_modules/zigbee2mqtt-windfront/dist/assets/RawNetworkMap-CxakDboU.js");
    const vm=require("node:vm");
    const project=vm.runInNewContext(src.slice(src.lastIndexOf("function fabricView("))+"; fabricView");
    // Include the pinned renderer: its sibling reduction runs after fabricView.
    const body=src.slice(src.indexOf("const A=[],E=[],I=[];for(const L of e.nodes)"),
        src.indexOf("},[e,o,c,f,t,i,r.showIcons]"));
    const render=vm.runInNewContext("(view,f=true)=>{const e=view;"+body+"}",{
        o:true,c:true,t:()=>"children",r:{},i:[],ng:{},Vl:{},
        bi:{NeighborIsParent:0,NeighborIsAChild:1,NeighborIsASibling:2,NoneOfTheAbove:3}
    });
    const nodes=["host","a","b","x","y","sensor"].map((ieeeAddr,i)=>({
        ieeeAddr,friendlyName:ieeeAddr,type:i===0?"Coordinator":i===5?"EndDevice":"Router"
    }));
    const row=(a,b,lqi,relationship=2)=>({source:nodes[a],target:nodes[b],lqi,relationship,depth:2});
    const links=[row(1,3,105),row(1,4,77),row(2,3,133),row(3,1,255),row(3,2,255),
        row(4,1,255),row(4,2,255),row(5,2,1,1)];
    for (const order of [links,links.slice().reverse()]) {
        const map={nodes,links:order,fabric:{aps:{a:"A",b:"B"}}};
        const edges=(min=0,siblings=true)=>Array.from(render(project(map,{}, {min,fresh:true},false),siblings)[1])
            .filter(e=>e.label!=="Ethernet").map(e=>e.source+">"+e.target+" "+e.label).sort();
        assert.deepEqual(edges(),["a>x 105","a>y 77","b>x 133","sensor>b 1"]);
        assert.deepEqual(edges(90),["a>x 105","b>x 133"]);
        assert.deepEqual(edges(0,false),["sensor>b 1"]);
    }
});

test("WindFront resolves a cached map import to the staged renderer revision",()=>{
    const dir="node_modules/zigbee2mqtt-windfront/dist/";
    const html=stagedAsset(dir+"index.html");
    const tag=html.match(/<script type="importmap">(.+?)<\/script>/);
    assert(tag && tag.index<html.indexOf('<script type="module"'));
    const file="./assets/RawNetworkMap-CxakDboU.js";
    const source=stagedAsset(dir+file);
    const hash=require("node:crypto").createHash("sha256").update(source).digest("hex").slice(0,16);
    assert.equal(JSON.parse(tag[1]).imports[file],file+"?fabric="+hash);
    assert(source.includes("AP → Router LQI"));
    const page=fs.readFileSync(dir+"assets/NetworkPage-DF2qu_X8.js","utf8");
    assert(page.includes('import("./RawNetworkMap-CxakDboU.js")'));
});
