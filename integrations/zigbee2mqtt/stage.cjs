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
function edit(file, pin, replacements) {
    const target = path.join(modules, file);
    if (fs.realpathSync(target) !== target) throw Error("Unexpected dependency link");
    let text = fs.readFileSync(target, "utf8");
    if (createHash("sha256").update(text).digest("hex") !== pin) throw Error("Reinstall pinned dependencies first: " + file);
    for (const [anchor, replacement] of replacements) {
        if (text.split(anchor).length !== 2) throw Error("Unexpected dependency shape");
        text = text.replace(anchor, replacement);
    }
    edits.push([target, text]);
}
// Keep the original pilot ID while exercising the public adapter name.
const managed = '["fabric", "ziggurat"]';
const entry = "    static async create(networkOptions, transportOptions, backupPath, adapterOptions) {";
edit("zigbee-herdsman/dist/adapter/adapter.js", "b3db038ada50c3a3937c64f56efd7a1e51980a18d41f6dbc0af0105a88879518", [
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
const restricted = '(process.env.ZIGGURAT_PILOT === "1" || process.env.ZIGGURAT_LIGHTING === "1")';
// A ZB-DL01 returns UNSUP_GENERAL_COMMAND only with default responses enabled.
// Keep the fallback outside Endpoint.configureReporting so Herdsman never
// records a reporting entry that the device explicitly rejected.
const configure = `                await endpoint.configureReporting(cluster, chunk.map((a) => ({
                    minimumReportInterval: convertReportingConfigTime(a.min),
                    maximumReportInterval: convertReportingConfigTime(a.max),
                    reportableChange: a.change,
                    attribute: a.attribute,
                })));`;
edit("zigbee-herdsman-converters/dist/lib/modernExtend.js", "72b2010acb27fe3d47a1f2100de0a026dcb124be95b1b9bbae5d2faf30648a33", [
    [configure, `                const attribute = cluster === "genOnOff" ? "onOff" : cluster === "genLevelCtrl" ? "currentLevel" : null;
                const dimmer = ${restricted} && read && attribute && config.length === 1 && chunk[0].attribute === attribute &&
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
edit("zigbee2mqtt/dist/extension/bridge.js", "64f25fdb48faa134172f7236963f31925af66ddb743e1156c545ee8d6301f736", [
    [permit, `        if (${restricted}) {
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
edit("zigbee2mqtt/dist/extension/publish.js", "2bae9f0f3656a95af664a2e98fd5688d10cac45df08e36a2c04c1dbf1311e344", [
    // A group send can complete without a single member receiving it.
    ["const optimistic = entitySettings.optimistic === undefined || entitySettings.optimistic;",
        'const optimistic = process.env.ZIGGURAT_LIGHTING !== "1" && (entitySettings.optimistic === undefined || entitySettings.optimistic);'],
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
// WindFront merges partial updates. Avoid touching MQTT, last_seen or cached state.
const connection = '        this.wss.on("connection", this.onWebSocketConnection);';
const frontendState = "            payload = data.message;";
edit("zigbee2mqtt/dist/extension/frontend.js", "1a9b2f6480558bde4bb752224e9c68689f0487dd319a9b9503de607d35e70cde", [
    [connection, `${connection}
        if (${restricted}) {
            this.pilotLinks = new WeakMap();
            this.pilotTimer = setInterval(() => {
                if (!this.wss.clients.size) return;
                for (const device of this.zigbee.devicesIterator(utils_1.default.deviceNotCoordinator)) {
                    const linkquality = device.zh.constructor.adapter.pilotLqi(device.zh);
                    if (this.pilotLinks.get(device.zh) === linkquality) continue;
                    this.pilotLinks.set(device.zh, linkquality);
                    this.onMQTTPublishMessageOrEntityState({entity:device, message:{linkquality}});
                }
            }, 3000);
        }`],
    ["        await super.stop();","        clearInterval(this.pilotTimer);\n        await super.stop();"],
    ["            const payload = this.state.get(device);","            const payload = {...this.state.get(device)};"],
    ["            if (device.zh.linkquality !== undefined) {",`            if (this.pilotLinks) {
                payload.linkquality = device.zh.constructor.adapter.pilotLqi(device.zh);
            } else if (device.zh.linkquality !== undefined) {`],
    [frontendState,`${frontendState}
            if (this.pilotLinks && data.entity.isDevice()) {
                const dev = data.entity.zh;
                payload = {...payload, linkquality:dev.constructor.adapter.pilotLqi(dev)};
            }`]
]);
const links = "        for (const [device, table] of lqis) {";
edit("zigbee2mqtt/dist/extension/networkMap.js", "6b0c9a01f77704f9bc61eb0527f341e959c5c33476988e35673d59d7e8803b9a", [
    [links, `        let fabricNodes;
        if (${restricted}) {
            const coordinator = [...failed.keys()].find(d => d.zh.type === "Coordinator");
            if (coordinator) {
                const adapter = coordinator.zh.constructor.adapter;
                for (const {node,rows} of await adapter.pilotRouters(lqis.get(coordinator) ?? [],topology.nodes)) {
                    topology.nodes.push(node);
                    lqis.set({ieeeAddr:node.ieeeAddr,zh:node},rows);
                }
                if (!adapter.legacyPilot) fabricNodes = new Map(topology.nodes.map(n=>[n.networkAddress,n.ieeeAddr]));
            }
        }
${links}`],
    ["                const link = {", `                // A stale table can still list a removed AP or a previous owner of this short address.
                if (fabricNodes && fabricNodes.get(neighbor.nwkAddress) !== neighborEui64) continue;
                const link = {`],
    ["                const definition = this.zigbee.resolveEntity(node.ieeeAddr).definition;",
     "                const definition = node.definition ?? this.zigbee.resolveEntity(node.ieeeAddr)?.definition;"],
    ["                if (neighbor.relationship > 3) {",`                if (${restricted} && neighbor.deviceType === 2 &&
                    neighbor.relationship !== 1) continue;
                if (neighbor.relationship > 3) {`]
]);
edit("zigbee2mqtt/dist/util/settings.schema.json", "0ccecaa2d28e886e2d289948d950ac7b60790fb0712659b029e89c5820791249",
    [['"zboss", "zoh"]', '"zboss", "zoh", "fabric", "ziggurat"]']]);
fs.copyFileSync(path.join(__dirname, "ziggurat.cjs"), path.join(modules, "zigbee-herdsman/dist/adapter/ziggurat.cjs"), fs.constants.COPYFILE_EXCL);
for (const [file, text] of edits) fs.writeFileSync(file, text);
