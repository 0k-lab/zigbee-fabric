"use strict";
const assert = require("node:assert/strict");
const http = require("node:http");
const {once} = require("node:events");
const {plan,confirm,readStatus} = require("../check-update.cjs");

module.exports = async function checkUpdate(pin,ota,elf) {
    const before={schema:1,started:true,role:"router",startup_block:null,
        peers:[{nwk:0,eui64:"0200000000000001",live:true}],
        backbone:{authenticated:true,rx_ok:40,tx_ok:50,rx_auth_failed:0,rx_malformed:0},
        nwk_reserved_through:4096,aps_reserved_through:4096,
        release_update:{running_offset:0x20000,boot_offset:0x20000,
            build:"00000001",elf_sha256:elf,largest_psram:1600000}};
    const expected=plan(before,pin,ota);
    const update=before.release_update;
    for (const change of [{boot_offset:0},{largest_psram:ota.length+31},{build:"00000002"},{build:10000000},{build:"00000000"}]) {
        assert.throws(()=>plan({...before,release_update:{...update,...change}},pin,ota));
    }
    const tampered=Buffer.from(ota);
    tampered[0]^=1;
    assert.throws(()=>plan(before,pin,tampered));
    const active={...update,boot_offset:0x420000,running_offset:0x420000,
        elf_sha256:expected.target.elf,build:"00000002"};
    const first={...before,nwk_reserved_through:8192,aps_reserved_through:8192,
        release_update:active,backbone:{...before.backbone,rx_ok:3,tx_ok:5}};
    const next={...first,backbone:{...first.backbone,rx_ok:4,tx_ok:6}};
    const run=(...samples)=>confirm(before,expected,async()=>samples.shift(),{timeout:2000,interval:1});
    const wait=(...samples)=>confirm(before,expected,async()=>samples.shift(),{timeout:100,interval:1});
    await run(null,before,{...first,startup_block:"restoring"},first,next);
    for (const change of [
        {release_update:{...active,boot_offset:0x20000}},
        {release_update:{...active,elf_sha256:"00".repeat(32)}},
        {release_update:{...active,build:"00000003"}},
        {startup_block:"storage_failed"},{aps_reserved_through:0},
        {peers:[{...first.peers[0],eui64:"02000000000000ab"}]},
        {backbone:{...next.backbone,rx_ok:2}},
        {backbone:{...next.backbone,authenticated:false}},
    ]) await assert.rejects(run(first,{...next,...change}),assert.AssertionError);
    await assert.rejects(wait(first,{...next,backbone:{...next.backbone,rx_ok:3}}),/two-way/);
    await assert.rejects(wait(before),/Previous firmware/);
    await assert.rejects(run(first,{...next,aps_reserved_through:4096}),/regressed/);
    await assert.rejects(wait(first,{...next,backbone:{...next.backbone,tx_ok:5}}),/two-way/);
    const commands=[];
    const server=http.createServer((req,res)=>{
        commands.push([req.method,req.url,req.headers.authorization]);
        if (commands.length===1) req.socket.destroy();
        else if (commands.length===2) res.end(JSON.stringify(next));
        else res.writeHead(302,{Location:"/another"}).end();
    });
    server.listen(0,"127.0.0.1");
    await once(server,"listening");
    try {
        const read=()=>readStatus("127.0.0.1","Bearer synthetic",server.address().port);
        assert.equal(await read(),null);
        assert.deepEqual(await read(),next);
        await assert.rejects(read(),/302/);
        assert.deepEqual(commands,Array(3).fill(["GET","/v1/status","Bearer synthetic"]));
    } finally {
        server.close();
    }
    console.log("Read-only OTA checks passed, including missing replies and wrong boot selection");
};
