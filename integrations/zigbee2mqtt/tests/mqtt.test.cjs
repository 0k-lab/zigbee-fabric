"use strict";
const {test} = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const {spawn} = require("node:child_process");
const net = require("node:net");
const {once} = require("node:events");
const {setTimeout: delay} = require("node:timers/promises");
const {fixture, expected, plug, network, addr} = require("./fixture.cjs");

const standalonePlug = require.main === module && process.argv[2] === "--standalone-plug";
const rust = standalonePlug || require.main !== module;
const name = standalonePlug ? "Managed plug through an Ethernet AP, MQTT and client recovery" :
    rust ? "Zigbee2MQTT with Rust coordinator and MQTT bridge/info" :
    "real Zigbee2MQTT: join, interview, MQTT commands, reports and restart";
function checkBridge(restartHost) {
    return test(name, {timeout:restartHost || standalonePlug ? 60000 : 30000}, t => exercise(t, restartHost));
}
module.exports = checkBridge;
if (require.main === module) checkBridge();

async function exercise(t, restartHost) {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(),"phase3-"));
    const broker = await require("aedes").Aedes.createBroker();
    const tcp = net.createServer(broker.handle);
    const device = standalonePlug ? "0x"+"a0".repeat(8) : plug;
    const lab = rust ? {url:process.env.ZIGGURAT_URL, history:[]} : await fixture();
    const identity = rust ? process.env.ZIGGURAT_EXPECTED_IEEE : expected;
    const panID = rust ? Number(process.env.ZIGGURAT_PAN_ID) : network.panID;
    const ext = rust ? [...Buffer.from(process.env.ZIGGURAT_EXT_PAN_ID,"hex")] : network.extendedPanID;
    let child, mqtt, logs = "";
    t.after(async () => {
        if (child?.exitCode === null && child.signalCode === null) {
            const exit = once(child,"exit");
            child.kill("SIGKILL");
            await exit;
        }
        mqtt?.end(true);
        tcp.close();
        broker.close();
        lab.close?.();
        fs.rmSync(dir, {recursive:true,force:true});
    });
    tcp.listen(0,"127.0.0.1");
    await once(tcp,"listening");
    const server = "mqtt://127.0.0.1:" + tcp.address().port;
    mqtt = await require("mqtt").connectAsync(server);
    const seen = [], interviews = [];
    mqtt.on("message", (topic,data) => {
        try {
            const msg = JSON.parse(data);
            seen.push([topic.slice(4),msg]);
            if (topic === "lab/bridge/event" && msg.type === "device_interview" && msg.data.ieee_address === device)
                interviews.push(msg.data.status);
        } catch {}
    });
    await mqtt.subscribeAsync("lab/#");
    const wait = async (topic, match, attempts=200) => {
        for (let i=0;i<attempts;i++) {
            const event = seen.find(([key,msg]) => key === topic && match(msg));
            if (event) return event[1];
            // The broker can publish its last will after the process exits.
            if (topic !== "bridge/state" && child.exitCode !== null) break;
            await delay(50);
        }
        throw Error("Missing " + topic + " " + JSON.stringify(lab.history.slice(-25)) + "\n" + logs.slice(-1800));
    };
    const start = async () => {
        seen.length = 0;
        child = spawn(process.execPath,["node_modules/zigbee2mqtt/index.js"],{
            cwd:__dirname,env:{HOME:dir,PATH:path.dirname(process.execPath),ZIGBEE2MQTT_DATA:dir,ZIGGURAT_EXPECTED_IEEE:identity,
                ZIGGURAT_TEST_WRITES:rust ? "0" : "1",
                ZIGGURAT_PILOT:standalonePlug ? "1" : undefined,
                ZIGGURAT_LIGHTING:rust && !standalonePlug ? process.env.ZIGGURAT_LIGHTING : undefined},
            stdio:["ignore","pipe","pipe"]});
        for (const stream of [child.stdout,child.stderr]) stream.on("data", b=>{logs = (logs + b).slice(-6000);});
        await wait("bridge/state", x => x.state === "online");
        const info = await wait("bridge/info", x => x.coordinator?.type === "Ziggurat");
        assert.equal(info.coordinator.ieee_address,identity);
        assert.equal(info.network.pan_id,panID);
        assert.equal(info.network.channel,25);
        assert.equal(info.network.extended_pan_id,"0x"+Buffer.from(ext).reverse().toString("hex"));
        assert.equal(info.config.advanced.network_key,undefined);
        assert.equal(info.permit_join,false);
    };
    const stop = async () => {
        const exit = once(child,"exit");
        child.kill("SIGTERM");
        const [code] = await exit;
        assert.equal(code,0,logs.slice(-900));
        if (!rust) assert.equal(lab.permit,0);
    };
    const send = (topic,msg) => mqtt.publishAsync("lab/"+topic,JSON.stringify(msg));
    fs.writeFileSync(path.join(dir,"configuration.yaml"),JSON.stringify({
        version:5,mqtt:{server,base_topic:"lab"},frontend:{enabled:false},homeassistant:{enabled:false},
        serial:{adapter:"ziggurat",port:lab.url},
        advanced:{channel:25,pan_id:panID,ext_pan_id:ext,network_key:Array(16).fill(0),
            log_output:["console"],log_level:"info",cache_state:false}
    }), {mode:0o600});
    await start();
    if (rust && !standalonePlug) {
        const coordinator = devices=>devices.some(d=>d.ieee_address===identity && d.type==="Coordinator");
        await wait("bridge/devices",coordinator);
        if (restartHost) {
            // Keep Zigbee2MQTT attached when the coordinator disappears.
            // The supervisor must start a fresh client with the same database.
            seen.length = 0;
            const exit = once(child,"exit");
            await restartHost();
            assert.deepEqual(await exit,[2,null],logs.slice(-900));
            await wait("bridge/state",x=>x.state === "offline");
            await start();
            await wait("bridge/devices",coordinator);
        }
        await stop();
        return;
    }
    await send("bridge/request/permit_join",{time:60});
    await wait("bridge/response/permit_join",x => x.status === "ok");
    if (standalonePlug) fs.writeFileSync("admit","",{flag:"wx"});
    else {
        assert.equal(lab.permit,60);
        lab.join();
    }
    const interviewed = x => x.some(d => d.ieee_address === device && d.model_id === (standalonePlug ? "lumi.plug" : "TS011F") &&
        d.interview_completed && d.supported && d.endpoints["1"].clusters.input.includes("genOnOff"));
    if (standalonePlug) {
        // A real interview can include herdsman retries of discovery reads.
        await wait("bridge/event",x=>x.type==="device_interview" &&
            x.data.ieee_address===device && x.data.status==="successful",600);
        // Aedes can deliver the event ahead of retained writes and suppress
        // their older sequence numbers. Request the committed inventory.
        await mqtt.subscribeAsync("lab/bridge/devices");
    }
    await wait("bridge/devices",interviewed);
    if (!standalonePlug) {
        assert(lab.history.includes("zdo-"+addr+"-2") && lab.history.includes("zdo-"+addr+"-4"));
        assert(lab.history.includes("zcl-0-0-0"));
    }
    await send("bridge/request/permit_join",{time:0});
    await wait("bridge/response/permit_join",x => x.status === "ok" && x.data.time === 0);
    if (standalonePlug) {
        const completed = interviews.length;
        const verify = async (action,state)=>{
            seen.length=0;
            await send(device+"/"+action,{state:action==="set" ? state : ""});
            await wait(device,x=>x.state===state);
        };
        await verify("set","ON");
        await verify("get","ON");
        seen.length=0;
        fs.writeFileSync("switched","",{flag:"wx"});
        await wait(device,x=>x.state==="OFF");
        const exit = once(child,"exit");
        child.kill("SIGKILL");
        assert.deepEqual(await exit,[null,"SIGKILL"]);
        await wait("bridge/state",x=>x.state==="offline");
        await start();
        await wait("bridge/devices",interviewed);
        await verify("get","OFF");
        await verify("set","ON");
        await verify("get","ON");
        await stop();
        assert.equal(interviews.length,completed,"Unexpected second interview");
        return;
    }
    assert.equal(lab.permit,0);
    for (const state of ["ON","OFF"]) {
        seen.length = 0;
        await send(plug+"/set",{state});
        await wait(plug,x => x.state === state);
        assert.equal(lab.state,Number(state === "ON"));
        seen.length = 0;
        const index = lab.history.length;
        await send(plug+"/get",{state:""});
        await wait(plug,x => x.state === state);
        assert(lab.history.slice(index).includes("zcl-6-0-0"));
    }
    seen.length = 0;
    lab.report(1);
    await wait(plug,x => x.state === "ON");
    await stop();
    await start();
    await wait("bridge/devices",interviewed);
    seen.length = 0;
    await send(plug+"/get",{state:""});
    await wait(plug,x => x.state === "OFF");

    // Cut the client after the simulated plug switches, before any reply.
    // An unconfirmed command is ambiguous. Reattach and read the plug once.
    const applied = Promise.withResolvers();
    const before = lab.history.length;
    lab.override = ({nwk,src,dst,cluster,data}) => {
        assert.deepEqual([nwk,src,dst,cluster,data[0]&3,data[2]],[addr,1,1,6,1,1]);
        lab.state = 1;
        applied.resolve();
    };
    const closed = once(lab.ws,"close");
    const exit = once(child,"exit");
    await send(plug+"/set",{state:"ON"});
    await applied.promise;
    child.kill("SIGKILL");
    assert.deepEqual(await exit,[null,"SIGKILL"]);
    await closed;
    delete lab.override;
    await wait("bridge/state",x=>x.state === "offline");
    assert.equal(lab.history.slice(before).filter(cmd=>cmd===48).length,1);

    const after = lab.history.length;
    await start();
    await wait("bridge/devices",interviewed);
    assert.equal(lab.permit,0);
    seen.length = 0;
    await send(plug+"/get",{state:""});
    await wait(plug,x=>x.state === "ON");
    await stop();
    const recovery = lab.history.slice(after);
    assert(recovery.includes("zcl-6-0-0"));
    assert(!recovery.some(cmd=>String(cmd).startsWith("zcl-6-1-")));
    assert(!recovery.includes("zdo-"+addr+"-2") && !recovery.includes("zdo-"+addr+"-4"));
}
