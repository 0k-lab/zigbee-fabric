"use strict";
// Synthetic descriptors, identities and reports. No physical device or MQTT broker.
const {test} = require("node:test");
const assert = require("node:assert/strict");
const {Adapter} = require("./node_modules/zigbee-herdsman/dist/adapter/adapter.js");
const Device = require("./node_modules/zigbee-herdsman/dist/controller/model/device.js").default;
const Entity = require("./node_modules/zigbee-herdsman/dist/controller/model/entity.js").default;
const zhc = require("zigbee-herdsman-converters");
const {fixture,network,expected,plug,addr,aps,fabric} = require("./fixture.cjs");
const logger = {debug(){},info(){},warning(){},error(){}};
require("zigbee-herdsman").setLogger(logger);
zhc.setLogger(logger);

// Model ID alone cannot distinguish Tuya plugs, valves and soil sensors.
const cases = [
    ["JR-ZPM03","TS011F","_TZ3000_okaz9tjs",undefined,100],
    ["TS011F_plug_1_1","TS011F","Zbeacon"],
    ["JR-ZPM01","TS011F","_TZ3000_ww6drja5"],
    ["T440","TS011F","_TZ3000_y4ona9me"],
    ["TS0001_power","TS0001","_TZ3000_kqvb5akv"],
    ["TS0011","TS0011","_TZ3000_9hpxg80k"],
    ["TS0012","TS0012","_TZ3000_fvh3pjaz",{left:1,right:2}],
    ["TS0013","TS0013","_TZ3000_wyhuocal",{left:1,center:2,right:3}],
    ["QBKG39LM","lumi.switch.b2lc04","LUMI",{left:1,right:2}],
    ["TS0115","TS0115","_TYZB01_vkwryfdr",{l1:1,l2:2,l3:3,l4:4,l5:7}],
    ["YSR-MINI-01_dimmer","ZB-DL01","YSRSAI"],
    ["SRTS-A01","lumi.airrtc.agl001","LUMI"],
    ["BRT-100-TRV","TS0601","_TZE200_b6wax7g0"],
    ["TH02Z","TS0201","_TZ3000_saiqcn0y"],
    ["WSDCGQ11LM","lumi.weather","LUMI"],
    ["IH-K663","TS0041","_TZ3000_fa9mlvja"],
    ["TS0601_soil_3","TS0601","_TZE284_aao3yzhs"],
    ["ZG-303Z","TS0601","_TZE200_wqashyqo"],
];

function synthetic(modelId,manufName,ids,appVersion) {
    const device = Device.fromDatabaseEntry({id:1,ieeeAddr:plug,nwkAddr:addr,type:"EndDevice",modelId,manufName,
        appVersion,interviewCompleted:true,endpoints:ids.map(epId=>({epId,profId:260,devId:0,inClusterList:[6],outClusterList:[],clusters:{}}))});
    for (const ep of device.endpoints) ep.getDevice=()=>device;
    return device;
}

test("Fabric model converters on loopback", {timeout:30000}, async t=>{
    const lab=await fixture();
    t.after(()=>lab.close());
    lab.revision=fabric;
    lab.zcl=true;
    process.env.ZIGGURAT_EXPECTED_IEEE=expected;
    process.env.ZIGGURAT_ZCL="1";
    const adapter=await Adapter.create({...network,networkKey:Array(16).fill(0)}, {adapter:"fabric",path:lab.url},"",{});
    t.after(()=>adapter.stop());
    await adapter.start();
    Entity.injectAdapter(adapter);
    const sent=[], states=new Map();
    const timeSync=Promise.withResolvers();
    lab.override=({ws,reply,confirm,cluster,src,dst,data})=>{
        // BRT-100 sends an asynchronous time update on its first data report.
        if (cluster===0xef00 && data[2]===0x24) timeSync.resolve({dst,data});
        else sent.push({cluster,dst,data});
        reply(1);confirm(17);confirm(18);
        const [fc,seq,cmd]=data;
        if (cluster===6 && (fc & 3)===1 && cmd<=1) states.set(dst,cmd);
        if (cluster===6 && !(fc & 3) && cmd===0)
            ws.send(aps(addr,6,dst,src,[24,seq,1,0,0,0,16,states.get(dst)]));
        else if (!(fc & 3) && cmd===2) ws.send(aps(addr,cluster,dst,src,[24,seq,4,0]));
        else if (!(fc & 16)) ws.send(aps(addr,cluster,dst,src,[24,seq,11,cmd,0]));
    };
    let sequence=0;
    for (const [model,id,vendor,channels,version] of cases) await t.test(model,async()=>{
        const device=synthetic(id,vendor,channels?Object.values(channels):[1],version);
        const def=await zhc.findByDevice(device);
        assert.equal(def?.model,model);
        if (channels) assert.deepEqual(def.endpoint(device),channels);
        const meta={device,mapped:def,state:{},options:{},logger};
        async function set(ep,key,value,cluster,channel) {
            const converter=def.toZigbee.find(c=>c.convertSet && c.key.includes(key));
            assert(converter,key);
            sent.length=0;
            await converter.convertSet(device.getEndpoint(ep),key,value,{...meta,message:{[key]:value},endpoint_name:channel});
            assert.equal(sent.length,1);
            assert.equal(sent[0].dst,ep);
            assert.equal(sent[0].cluster,cluster);
            return sent[0].data.subarray(2);
        }
        async function receive(ep,cluster,data,values,type="attributeReport") {
            const msg={endpoint:device.getEndpoint(ep),device,cluster,type,data,meta:{zclTransactionSequenceNumber:++sequence}};
            const result={};
            for (const c of def.fromZigbee.filter(c=>c.cluster===cluster && c.type.includes(type)))
                Object.assign(result,await c.convert(def,msg,v=>Object.assign(result,v),{},meta));
            for (const [key,value] of Object.entries(values)) assert.equal(result[key],value,key);
        }
        const datapoint=(dp,value)=>({seq:1,dpValues:[{dp,datatype:2,data:Buffer.from([0,0,0,value])}]});
        switch(model) {
            case "SRTS-A01":
                assert.deepEqual([...(await set(1,"occupied_heating_setpoint",21,0x201))],[2,18,0,41,52,8]);
                return receive(1,"hvacThermostat",{occupiedHeatingSetpoint:2100},{occupied_heating_setpoint:21});
            case "BRT-100-TRV": {
                const bytes=await set(1,"current_heating_setpoint",21,0xef00);
                assert.equal(bytes[0],0);
                assert.deepEqual([...bytes.subarray(3)],[2,2,0,4,0,0,0,21]);
                await receive(1,"manuSpecificTuya",datapoint(2,21),{current_heating_setpoint:21},"commandDataReport");
                const sync=await timeSync.promise;
                assert.equal(sync.dst,1);
                assert.equal(sync.data.readUInt16LE(3),8);
                assert.equal(sync.data.length,13);
                return;
            }
            case "TH02Z": case "WSDCGQ11LM":
                await receive(1,"msTemperatureMeasurement",{measuredValue:2150},{temperature:21.5});
                return receive(1,"msRelativeHumidity",{measuredValue:4540},{humidity:45.4});
            case "IH-K663":
                return receive(1,"genOnOff",{value:1},{action:"double"},"commandTuyaAction");
            case "TS0601_soil_3": case "ZG-303Z":
                return receive(1,"manuSpecificTuya",datapoint(model==="ZG-303Z"?107:3,52),{soil_moisture:52},"commandDataReport");
            case "YSR-MINI-01_dimmer":
                assert.deepEqual([...(await set(1,"brightness",123,8)).subarray(0,2)],[4,123]);
                await receive(1,"genLevelCtrl",{currentLevel:123},{brightness:123});
                break;
        }
        for (const [channel,ep] of Object.entries(channels??{"":1})) {
            const suffix=channel?"_"+channel:"";
            for (const [value,code] of [["ON",1],["OFF",0]]) {
                const bytes=await set(ep,"state",value,6,channel||undefined);
                assert.deepEqual([...bytes],[code]);
                const read=def.toZigbee.find(c=>c.convertGet && c.key.includes("state"));
                const count=sent.length;
                await read.convertGet(device.getEndpoint(ep),"state",{...meta,endpoint_name:channel||undefined});
                assert.equal(sent.length,count+1);
                assert.deepEqual([sent.at(-1).dst,sent.at(-1).cluster,...sent.at(-1).data.subarray(2)],[ep,6,0,0,0]);
                await receive(ep,"genOnOff",{onOff:code},{["state"+suffix]:value});
            }
        }
    });
});
