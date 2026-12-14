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

const rust = require.main !== module;
const name = rust ? "Zigbee2MQTT with Rust coordinator and MQTT bridge/info" :
    "real Zigbee2MQTT: join, interview, MQTT commands, reports and restart";
test(name, {timeout:30000}, async t => {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(),"phase3-"));
    const broker = require("aedes")();
    const tcp = net.createServer(broker.handle);
    const lab = rust ? {url:process.env.ZIGGURAT_URL, history:[]} : await fixture();
    const identity = rust ? process.env.ZIGGURAT_EXPECTED_IEEE : expected;
    const panID = rust ? Number(process.env.ZIGGURAT_PAN_ID) : network.panID;
    const ext = rust ? [...Buffer.from(process.env.ZIGGURAT_EXT_PAN_ID,"hex")] : network.extendedPanID;
    let child, mqtt, logs = "";
    t.after(async () => {
        if (child?.exitCode === null) child.kill("SIGKILL");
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
    const seen = [];
    mqtt.on("message", (topic,data) => {
        try { seen.push([topic.slice(4),JSON.parse(data)]); } catch {}
    });
    await mqtt.subscribeAsync("lab/#");
    const wait = async (topic, match) => {
        for (let i=0;i<200;i++) {
            const event = seen.find(([key,msg]) => key === topic && match(msg));
            if (event) return event[1];
            if (child.exitCode !== null) break;
            await delay(50);
        }
        throw Error("Missing " + topic + " " + JSON.stringify(lab.history.slice(-25)) + "\n" + logs.slice(-1800));
    };
    const start = async () => {
        seen.length = 0;
        child = spawn(process.execPath,["node_modules/zigbee2mqtt/index.js"],{
            cwd:__dirname,env:{HOME:dir,PATH:path.dirname(process.execPath),ZIGBEE2MQTT_DATA:dir,ZIGGURAT_EXPECTED_IEEE:identity,
                ZIGGURAT_TEST_WRITES:rust ? "0" : "1",
                ZIGGURAT_LIGHTING:rust ? process.env.ZIGGURAT_LIGHTING : undefined},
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
        child.kill("SIGTERM");
        const [code] = await once(child,"exit");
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
    if (rust) {
        await wait("bridge/devices",devices=>devices.some(d=>d.ieee_address===identity && d.type==="Coordinator"));
        await stop();
        return;
    }
    await send("bridge/request/permit_join",{time:60});
    await wait("bridge/response/permit_join",x => x.status === "ok");
    assert.equal(lab.permit,60);
    lab.join();
    const interviewed = x => x.some(d => d.ieee_address === plug && d.model_id === "TS011F" &&
        d.interview_completed && d.supported && d.endpoints["1"].clusters.input.includes("genOnOff"));
    await wait("bridge/devices",interviewed);
    assert(lab.history.includes("zdo-"+addr+"-2") && lab.history.includes("zdo-"+addr+"-4"));
    assert(lab.history.includes("zcl-0-0-0"));
    await send("bridge/request/permit_join",{time:0});
    await wait("bridge/response/permit_join",x => x.status === "ok" && x.data.time === 0);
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
    await stop();
});
