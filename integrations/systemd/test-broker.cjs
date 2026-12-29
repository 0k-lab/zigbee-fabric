// Test-only broker for the isolated amd64 package check. No Zigbee commands.
"use strict";
const assert = require("node:assert/strict");
const fs = require("node:fs");
const net = require("node:net");
const {once} = require("node:events");
const {createRequire} = require("node:module");

async function main() {
    const {Aedes} = createRequire(process.argv[2] + "/package.json")("aedes");
    const config = JSON.parse(fs.readFileSync(process.argv[4] || "configuration.yaml"));
    const base = "test/zigbee2mqtt";
    const broker = await Aedes.createBroker();
    broker.authenticate = (client, name, secret, done)=>{
        client.viewer=name==="fabric-view";
        done(null,client.viewer ? secret?.toString()==="synthetic-view" :
            name==="fabric-test" && secret?.toString()==="synthetic");
    };
    broker.authorizePublish=(client,packet,done)=>done(client?.viewer ? Error("read only") : null);
    const tcp = net.createServer(broker.handle);
    tcp.listen(28884,"127.0.0.1");
    await once(tcp,"listening");
    const seen = new Set();
    broker.on("publish", ({topic,payload})=>{
        if (topic===base+"/bridge/info") {
            const info = JSON.parse(payload);
            assert.equal(info.coordinator.ieee_address,process.argv[3]);
            assert.equal(info.network.pan_id,config.advanced.pan_id);
            assert.equal(info.network.channel,config.advanced.channel);
            assert.equal(info.permit_join,false);
            seen.add("info");
        }
        if (topic===base+"/bridge/state" && JSON.parse(payload).state==="online") seen.add("online");
        if (seen.size===2) fs.writeFileSync("verified","");
    });
    fs.writeFileSync("listening","");
}
main().catch(error=>{console.error(error);process.exit(1);});
