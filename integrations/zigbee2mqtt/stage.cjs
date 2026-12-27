// Install only into this disposable, lockfile-pinned tree. No global modules.
"use strict";
const fs = require("node:fs");
const {createHash} = require("node:crypto");
const path = require("node:path");
// The installed pilot runs from its original guest directory.
const root = path.resolve(__dirname, process.argv[2] === "--test"
    ? "../../build/zigbee2mqtt" : "../../.cache/phase3");
const modules = path.join(root, "node_modules");
const edits = [];
function edit(file, pin, replacements, suffix="") {
    const target = path.join(modules, file);
    if (fs.realpathSync(target) !== target) throw Error("Unexpected dependency link");
    let text = fs.readFileSync(target, "utf8");
    if (createHash("sha256").update(text).digest("hex") !== pin) throw Error("Reinstall pinned dependencies first: " + file);
    for (const [anchor, replacement] of replacements) {
        if (text.split(anchor).length !== 2) throw Error("Unexpected dependency shape");
        text = text.replace(anchor, replacement);
    }
    text += suffix;
    edits.push([target, text]);
    return {target,text};
}
// Keep the original pilot ID while exercising the public adapter name.
const managed = '["fabric", "ziggurat"]';
const entry = "    static async create(networkOptions, transportOptions, backupPath, adapterOptions) {";
edit("zigbee-herdsman/dist/adapter/adapter.js", "2bf7f5b2c2fb7617fdee9f782bf0d008db9e384d822a41e5717aac58cd89da66", [
    // A managed WebSocket never uses the native serial transport. Defer
    // loading it so the same observer also runs on riscv64 without bindings.
    ['const adapterDiscovery_1 = require("./adapterDiscovery");',""],
    ['const transport_1 = require("./transport");',""],
    ['        this.transport = new transport_1.AdapterTransport(transportOptions);',
        '        if (' + managed + '.includes(transportOptions.adapter)) return;\n        this.transport = new (require("./transport").AdapterTransport)(transportOptions);'],
    [entry, entry + '\n        if (' + managed + '.includes(transportOptions.adapter)) return new (require("./ziggurat.cjs"))(networkOptions, transportOptions, backupPath, adapterOptions);\n        const adapterDiscovery_1 = require("./adapterDiscovery");']
]);
// The managed lab profile does not implement Green Power. Keep the ordinary
// permit path, especially close on stop(), independent of the GP broadcast.
edit("zigbee-herdsman/dist/controller/controller.js", "d6905398ec5d67c444a806726d6f71b6fa34a7ff92af44decf1c7496ab8c7b1e",
    ["time, device?.networkAddress", "0"].map(args => {
        const call = "await this.#greenPower.permitJoin(" + args + ");";
        return [call, 'if (!' + managed + '.includes(this.options.transport.adapter)) ' + call];
    }));
// Apply the limit before Herdsman starts its countdown and the bridge replies.
const managedPolicy = '(process.env.ZIGGURAT_PILOT === "1" || process.env.ZIGGURAT_LIGHTING === "1" || process.env.ZIGGURAT_ZCL === "1")';
// A ZB-DL01 returns UNSUP_GENERAL_COMMAND only with default responses enabled.
// Keep the fallback outside Endpoint.configureReporting so Herdsman never
// records a reporting entry that the device explicitly rejected.
const configure = `                await endpoint.configureReporting(cluster, chunk.map((a) => ({
                    minimumReportInterval: convertReportingConfigTime(a.min),
                    maximumReportInterval: convertReportingConfigTime(a.max),
                    reportableChange: a.change,
                    attribute: a.attribute,
                })));`;
edit("zigbee-herdsman-converters/dist/lib/modernExtend.js", "7dade32a8f0ffc6c5ad7378449348ce1bf98a8b7e15f44c8b1d56a0a864087db", [
    [configure, `                const attribute = cluster === "genOnOff" ? "onOff" : cluster === "genLevelCtrl" ? "currentLevel" : null;
                const dimmer = ${managedPolicy} && read && attribute && config.length === 1 && chunk[0].attribute === attribute &&
                    entity.modelID === "ZB-DL01" && entity.manufacturerName === "YSRSAI" && endpoint.ID === 1;
                try {
                    await endpoint.configureReporting(cluster, chunk.map((a) => ({
                        minimumReportInterval: convertReportingConfigTime(a.min),
                        maximumReportInterval: convertReportingConfigTime(a.max),
                        reportableChange: a.change,
                        attribute: a.attribute,
                    })), dimmer ? {disableDefaultResponse:false} : undefined);
                } catch (error) {
                    if (!dimmer || error.defaultResponseStatus !== 0x82) throw error;
                    const result = await endpoint.read(cluster, [attribute]);
                    if (!Number.isInteger(result?.[attribute]) || result[attribute] < 0 ||
                        result[attribute] > (attribute === "onOff" ? 1 : 254)) throw error;
                    logger_1.logger.info("ZB-DL01 " + attribute + " reporting unsupported (0x82), verified by read", "zhc:setupattribute");
                    continue endpointsLoop;
                }`],
    ["    for (const endpoint of endpoints) {\n        logger_1.logger.debug(`Configure reporting:",
     "    endpointsLoop: for (const endpoint of endpoints) {\n        logger_1.logger.debug(`Configure reporting:"]
]);
const permit = "        await this.zigbee.permitJoin(time, device);";
edit("zigbee2mqtt/dist/extension/bridge.js", "0d1c8efda022f1a8aef04d12b7911d852dce603097c1a2ce52715e69c5030f15", [
    [permit, `        if (${managedPolicy}) {
            if (device) throw new Error("Choose All for router admission");
            const value = typeof message === "object" ? message.time : message;
            if (!["number","string"].includes(typeof value) || !/^[0-9]{1,3}$/.test(String(value)) || !(time >= 0 && time <= 254))
                throw new Error("Invalid join duration");
            time = Math.min(60, time);
        }
${permit}`]
]);
// A successful send is not a state measurement. Use fresh reports or a fallback read
// through the regular fromZigbee path, including multi-endpoint state keys.
const convert = "                    const result = await converter.convertSet(localTarget, key, value, meta);";
edit("zigbee2mqtt/dist/extension/publish.js", "eacc298660a8e9a160697f566add003f82e5fdc241f8f4b616d9eb6593dcf046", [
    // A group send can complete without a single member receiving it.
    ["const optimistic = entitySettings.optimistic === undefined || entitySettings.optimistic;",
        'const optimistic = process.env.ZIGGURAT_LIGHTING !== "1" && process.env.ZIGGURAT_ZCL !== "1" && (entitySettings.optimistic === undefined || entitySettings.optimistic);'],
    [convert, `                    if (process.env.ZIGGURAT_PILOT === "1") {
                        const command = String(value).toUpperCase();
                        if (!device || key !== "state" || !["ON","OFF","TOGGLE"].includes(command) ||
                            !localTarget.supportsInputCluster("genOnOff")) throw new Error("Pilot supports individual On/Off relays only");
                        const outcome = await localTarget.constructor.adapter.pilotControl(localTarget, command,
                            () => converter.convertSet(localTarget, key, value, meta));
                        logger_1.default.info("Pilot " + re.name + " ep=" + localTarget.ID + " " + command + " " +
                            Object.entries(outcome).map(([name,value]) => name + "=" + value).join(" "));
                        if (!outcome.superseded && command !== "TOGGLE" && command !== outcome.state)
                            throw new Error("Relay readback differs from command");
                        usedConverters[endpointOrGroupID].push(converter);
                        continue;
                    }
${convert}`]
]);
// WindFront merges partial updates. Never insert display values in MQTT,
// last_seen, or the cached device state.
const connection = '        this.wss.on("connection", this.onWebSocketConnection);';
const frontendState = "            payload = data.message;";
edit("zigbee2mqtt/dist/extension/frontend.js", "255cecb6568b4dc01c898af8df5afa5b5bb3e1bfaaf86fc50224050f41fd5f0e", [
    [connection, `${connection}
        if (${managedPolicy}) {
            const names = JSON.parse(process.env.ZIGGURAT_AP_NAMES || "{}");
            if (!names || typeof names !== "object" || Array.isArray(names) ||
                Object.values(names).some(name => typeof name !== "string" || !name.trim()))
                throw new Error("ZIGGURAT_AP_NAMES must map IEEE addresses to labels");
            const routerAt = nwk => {
                const zh = this.zigbee.zhController.getDeviceByNetworkAddress(nwk);
                if (zh?.type === "Router")
                    return {ieeeAddr:zh.ieeeAddr, name:settings.getDevice(zh.ieeeAddr)?.friendly_name ?? "0x"+nwk.toString(16)};
            };
            this.fabricLinks = dev => dev.constructor.adapter.pilotLinks(dev,names,routerAt);
            const previous = new WeakMap();
            this.pilotTimer = setInterval(() => {
                if (!this.wss.clients.size) return;
                for (const device of this.zigbee.devicesIterator(utils_1.default.deviceNotCoordinator)) {
                    const links = this.fabricLinks(device.zh);
                    const signature = JSON.stringify(links);
                    if (previous.get(device.zh) === signature) continue;
                    previous.set(device.zh, signature);
                    this.onMQTTPublishMessageOrEntityState({entity:device, message:{}, links});
                }
            }, 3000);
        }`],
    ["        await super.stop();","        clearInterval(this.pilotTimer);\n        await super.stop();"],
    ["            const payload = this.state.get(device);","            const payload = {...this.state.get(device)};"],
    ["            if (device.zh.linkquality !== undefined) {",`            if (this.fabricLinks) {
                Object.assign(payload,this.fabricLinks(device.zh));
            } else if (device.zh.linkquality !== undefined) {`],
    [frontendState,`${frontendState}
            if (this.fabricLinks && data.entity.isDevice())
                payload = {...payload, ...(data.links ?? this.fabricLinks(data.entity.zh))};`]
]);

// Reuse the native LQI icon, colors and low-LQI filter. Labels distinguish
// APs from neighboring routers. All dynamic values remain React text.
function fabricBadge(react, Lqi, state, title) {
    const details = state.fabric_lqi;
    const icon = value => value == null ? "—" : react.jsx(Lqi,{value});
    const badge = (text,children) => ({"data-tip":text,"aria-label":text,children});
    const clock = iso => new Date(iso).toLocaleTimeString();
    // Keep old measurements out of the live signal colors and Low LQI filter.
    const historical = (tip,text) => badge("Stale · "+tip,"Stale · "+text);
    if (Array.isArray(details?.aps)) {
        const {aps,device_sampled_at:at,best_peer:peer} = details;
        const summary = aps.map(a=>a.name+" "+(a.at_device ?? "—")).join(" · ");
        const tip = [at ? "LQI at device · "+clock(at) : "No fresh device table",summary,
            peer && "Mesh: "+peer.name+" "+peer.lqi].filter(Boolean).join("\n");
        const mesh = peer && !aps.some(a=>a.at_device!=null);
        if (details.stale) {
            const values = aps.map(a=>a.at_device).filter(value=>value!=null);
            const text = mesh ? "Mesh "+peer.lqi : aps.length>2 && values.length ?
                "Best AP "+Math.max(...values) : summary;
            return historical(tip,text || "—");
        }
        if (mesh) return badge(tip,["Mesh ",icon(peer.lqi)]);
        if (aps.length>2) return badge(tip,["Best AP ",icon(state.linkquality)]);
        return badge(tip,aps.length ? aps.map((a,index)=>react.jsxs("span",{
            className:"inline-flex items-center gap-1",children:[a.name,icon(a.at_device)]
        },index)) : "—");
    }
    if (Array.isArray(details?.parents)) {
        const p = details.parents;
        const tip = p.length===1 ? "LQI at "+p[0].name+" · "+clock(p[0].sampled_at) :
            p.length ? "Multiple parents reported" : "No fresh parent measurement";
        if (details.stale) return historical(tip,p.length===1 ? p[0].lqi : "—");
        return badge(tip,icon(state.linkquality));
    }
    return badge(title,react.jsx(Lqi,{value:state.linkquality}));
}
const windfront = "zigbee2mqtt-windfront/dist/";
const assets = windfront+"assets/";
function patchAsset(file,pin,replacements,suffix) {
    return patchStatic(assets+file,pin,replacements,suffix);
}
function patchStatic(file,pin,replacements,suffix) {
    const {target,text} = edit(file,pin,replacements,suffix);
    // The static server prefers the shipped precompressed copy.
    const br = target+".br";
    if (fs.realpathSync(br)!==br) throw Error("Unexpected dependency link");
    edits.push([br,require("node:zlib").brotliCompressSync(text)]);
    return text;
}

// WindFront diffs the merged device state for both activity feeds.
// Exclude the display overlay alongside last_seen, keeping normal LQI
// changes from other, unmanaged Zigbee2MQTT sources.
const ignoreLastSeen = 'i.delete("last_seen");';
patchAsset("index-CZ6p8p5_.js","243649e6c7347c15bf915eebecdf791075e3de723dceecd23dab47e25e2fcfbd",[
    [ignoreLastSeen,ignoreLastSeen+'if(i.delete("fabric_lqi"))i.delete("linkquality");']
]);
function patchBadge(file,pin,react,component,state,title) {
    const anchor = `"data-tip":${title},children:${react}.jsx(${component},{value:${state}.linkquality})`;
    const props = `...fabricBadge(${react},${component},${state},${title})`;
    patchAsset(file,pin,[[anchor,props]],"\n"+fabricBadge.toString()+"\n");
}
patchBadge("HomePage--kbBt0r0.js","2f0381acd40a3898c32c4acb94ed1b715cfc328eb4fd00fe826b200d9a29c3fa","e","Se","n","b(p=>p.lqi)");
patchBadge("DeviceCard-DwpS3wYN.js","2b48ee2b794fbdf3f674e78f2b934b9d122c8ff646f39af2b8abb455d5ea02fb","s","D","t","l(a=>a.lqi)");
const {fabricSnapshot,fabricView,fabricToolbar}=require("./fabric-map.cjs");
const {table}=require("./observer/observe.cjs");
const mapFile = "RawNetworkMap-CxakDboU.js";
const mapSource = patchAsset(mapFile,"881a674f517ec38cdb8fc8e30ff9219144b8753d4127e39e5b47425d0dec14b1",[
    ["({sourceIdx:n,map:e})=>{const{t}=I0",`({sourceIdx:n,map:rawMap})=>{
        const availability=hU(fU(state=>rawMap.fabric?state.availability[n]:undefined));
        const [filters,setFilters]=$.useState({min:0,fresh:true,routes:false,destination:""});
        const until=rawMap.fabric?.started+330000;
        const [expired,setExpired]=$.useState(()=>Date.now()>=until);
        $.useEffect(()=>{
            if (!rawMap.fabric) return;
            const timer=setTimeout(()=>setExpired(true),Math.max(0,until-Date.now()));
            return ()=>clearTimeout(timer);
        },[until]);
        const view=$.useMemo(()=>rawMap.fabric?fabricView(rawMap,availability,filters,expired):null,
            [rawMap,availability,filters,expired]);
        const e=view??rawMap;
        const{t}=I0`],
    // The stock sibling map keeps one row per source. Each receiver
    // contributes an independent AP measurement, even from the same AP.
    ["if(L.relationship===bi.NeighborIsASibling){const N=C.get(L.source.ieeeAddr);",
     "if(L.relationship===bi.NeighborIsASibling&&!view?.isAP(L.source.ieeeAddr)){const N=C.get(L.source.ieeeAddr);"],
    ["return[A,E]},[e,o,c,f,t,i,r.showIcons]", "return view?view.graph(A,E):[A,E]},[e,o,c,f,t,i,r.showIcons]"],
    // Recreate the WebGL scene when changing layers. Its edge materials
    // otherwise retain neighbor colors for reused endpoint pairs.
    ["canCollapse:C,onClose:P}):null})]})]})});export{ZY",
     'canCollapse:C,onClose:P}):null},filters.routes?"routes":"neighbors")]})]})});export{ZY'],
    ['clusterAttribute:r.layoutType.startsWith("forceDirected")','clusterAttribute:!filters.routes&&r.layoutType.startsWith("forceDirected")'],
    ["de.jsx(PY,{graphRef:p,", "de.jsx(PY,{routes:filters.routes,graphRef:p,"],
    ["setShowSiblings:u})=>", "setShowSiblings:u,routes:activeRoutes})=>"],
    ...["r","o","c"].map(flag=>{
        const start='de.jsx(ts,{className:`btn btn-square btn-neutral btn-sm tooltip-bottom ${'+flag+'?';
        return [start,"!activeRoutes&&"+start];
    }),
    ["de.jsx(LY,{}),de.jsxs", "de.jsx(LY,{}),view&&fabricToolbar(de,rawMap,view,filters,setFilters,expired),de.jsxs"]
],"\n"+fabricView.toString()+"\n"+fabricToolbar.toString()+"\n");

// The upstream filename hash predates our patches. The no-store HTML
// resolves even a cached NetworkPage's import to the current map module.
const mapPath = "./assets/"+mapFile;
const revision = createHash("sha256").update(mapSource).digest("hex").slice(0,16);
const importMap = JSON.stringify({imports:{[mapPath]:mapPath+"?fabric="+revision}});
const moduleTag = '<script type="module"';
patchStatic(windfront+"index.html","6a0ed9559a90dc24227c91a36fc0d540efe987640ee8b06d06f33d03bae2f8de",[
    [moduleTag,'<script type="importmap">'+importMap+'</script>\n  '+moduleTag]
]);

const links = "        for (const [device, table] of lqis) {";
edit("zigbee2mqtt/dist/extension/networkMap.js", "6b0c9a01f77704f9bc61eb0527f341e959c5c33476988e35673d59d7e8803b9a", [
    ["        const lqis = new Map();",`        const lqis = new Map();
        const managed=${managedPolicy};
        const started=Date.now();
        const identity=()=>Array.from(this.zigbee.devicesIterator(d=>d.type!=="GreenPower"),
            d=>d.ieeeAddr+"@"+d.zh.networkAddress).sort().join(",");
        const initial=managed && identity();
        const host=managed && [...this.zigbee.devicesIterator(d=>d.type==="Coordinator")][0];
        const inventory=host && await host.zh.constructor.adapter.refreshAccessPoints();
        const assert=require("node:assert/strict");
        const readTable=${table.toString()};
        const unsupported=[];
        const readRoutes=async (adapter,device)=>{
            try { return await readTable(adapter,device.networkAddress,0x32); }
            catch (error) {
                // NOT_SUPPORTED is a terminal reply. Avoid a second RF request
                // and the stock five-second congestion delay for this table.
                if (error.zdoStatus!==0x84) throw error;
                unsupported.push(device.ieeeAddr);
                return [];
            }
        };`],
    ["await device.zh.routingTable()",`managed
                        ? await readRoutes(device.zh.constructor.adapter,device.zh)
                        : await device.zh.routingTable()`],
    [links, `        let fabricNodes;
        if (managed) {
            const coordinator = [...failed.keys()].find(d => d.zh.type === "Coordinator");
            if (coordinator) {
                const adapter = coordinator.zh.constructor.adapter;
                const names = JSON.parse(process.env.ZIGGURAT_AP_NAMES || "{}");
                const aps = {};
                for (const {node,rows} of await adapter.pilotRouters(topology.nodes)) {
                    const ap={ieeeAddr:node.ieeeAddr,zh:node};
                    aps[node.ieeeAddr]=names[node.ieeeAddr] ?? "AP "+node.networkAddress.toString(16).padStart(4,"0");
                    topology.nodes.push(node);
                    lqis.set(ap,rows);
                    if (includeRoutes) {
                        try { routingTables.set(ap,await readRoutes(adapter,node)); }
                        catch { node.failed.push("routingTable"); }
                    }
                }
                if (inventory!==await adapter.refreshAccessPoints() || initial!==identity())
                    throw Error("Fabric inventory changed during scan. Reload the map.");
                fabricNodes = fabricSnapshot(topology,started,aps,routingTables,includeRoutes);
                if (includeRoutes) topology.fabric.unsupported=unsupported;
            }
        }
${links}`],
    ["                const link = {", `                // A stale table can still list a removed AP or a previous owner of this short address.
                if (fabricNodes && fabricNodes.get(neighbor.nwkAddress) !== neighborEui64) continue;
                const link = {`],
    ["                const definition = this.zigbee.resolveEntity(node.ieeeAddr).definition;",
     "                const definition = node.definition ?? this.zigbee.resolveEntity(node.ieeeAddr)?.definition;"],
    ["                if (neighbor.relationship > 3) {",`                if (${managedPolicy} && neighbor.deviceType === 2 &&
                    neighbor.relationship !== 1) continue;
                if (neighbor.relationship > 3) {`]
],"\n"+fabricSnapshot.toString()+"\n");
edit("zigbee2mqtt/dist/util/settings.schema.json", "b9b541209d9397c5a7bd0fd9b959635e5ac808f2c434c0d3dba39c0286e0f416",
    [['"zboss", "zoh"]', '"zboss", "zoh", "fabric", "ziggurat"]']]);
fs.copyFileSync(path.join(__dirname, "ziggurat.cjs"), path.join(modules, "zigbee-herdsman/dist/adapter/ziggurat.cjs"), fs.constants.COPYFILE_EXCL);
for (const [file, text] of edits) fs.writeFileSync(file, text);
