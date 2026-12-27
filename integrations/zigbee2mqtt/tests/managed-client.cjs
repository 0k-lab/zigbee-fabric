// Run only from the Rust loopback fixture. No network formation or key import.
"use strict";
const assert = require("node:assert/strict");
const {Controller} = require("zigbee-herdsman");
const fs = require("node:fs");
const path = require("node:path");
const dir = fs.mkdtempSync(path.join(require("node:os").tmpdir(), "managed-"));
const {ZIGGURAT_URL, ZIGGURAT_PAN_ID, ZIGGURAT_EXT_PAN_ID, ZIGGURAT_EXPECTED_IEEE} = process.env;
const controller = new Controller({
    network:{panID:Number(ZIGGURAT_PAN_ID), extendedPanID:Array.from(Buffer.from(ZIGGURAT_EXT_PAN_ID,"hex")),
        networkKey:Array(16).fill(0), channelList:[25]},
    transport:{adapter:"ziggurat", path:ZIGGURAT_URL},
    databasePath:path.join(dir,"database.db"),
    backupPath:path.join(dir,"coordinator_backup.json")
});
async function run() {
    assert.equal(await controller.start(),"resumed");
    try {
        const [coordinator] = controller.getDevicesByType("Coordinator");
        assert.equal(coordinator.ieeeAddr, ZIGGURAT_EXPECTED_IEEE);
        const ep = coordinator.getEndpoint(1);
        assert.equal(ep.profileID,260);
        assert.equal(ep.deviceID,8);
        assert(ep.supportsInputCluster("genBasic"));
        assert.equal((await controller.getNetworkParameters()).nwkUpdateID,66);
        console.log("Controller resumed, managed identity and active/simple descriptors verified");
    } finally {
        await controller.stop();
    }
}
run().finally(() => fs.rmSync(dir,{recursive:true,force:true})).then(() => require("./mqtt.test.cjs")()).catch(error => {
    console.error(error.message);
    process.exit(1);
});
