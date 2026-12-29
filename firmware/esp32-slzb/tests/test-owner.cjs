"use strict";
const crypto = require("node:crypto");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const {execFileSync} = require("node:child_process");
const {sign,publicPin,checkImage} = require("../sign.cjs");

const {privateKey:key} = crypto.generateKeyPairSync("ec",{namedCurve:"prime256v1"});
const pin = publicPin(key);
const sha = data => crypto.createHash("sha256").update(data).digest();
function image(gbl) {
    const data = Buffer.alloc(9000 + (gbl?.length || 0));
    if (gbl) {
        data.set(sha(gbl),2000);
        data.set(gbl,3000);
    }
    data.set([0xe9,6,2,0x4f]);
    data[12] = 9;
    data[23] = 1;
    data.writeUInt32LE(0xabcd5432,32);
    data.write("ziggurat_slzb_esp32s3_u",80);
    data.set(crypto.randomBytes(32),176);
    data.write("ZBF-U-v1:" + pin,1024);
    data.set(crypto.createHash("sha256").update(data.subarray(0,-32)).digest(),data.length-32);
    return data;
}
const current = image(), next = image(), mac = "020000000001";
const {plan} = require("../check-update.cjs");
const before = {schema:1,role:"router",started:true,startup_block:null,
    peers:[{nwk:0,live:true,eui64:"0200000000000001"}],
    backbone:{authenticated:true,rx_auth_failed:0,rx_malformed:0,tx_ok:10,rx_ok:1},
    nwk_reserved_through:4096,aps_reserved_through:4096,
    owner_update:{running_offset:0x420000,boot_offset:0x420000,largest_psram:next.length+64,
        elf_sha256:checkImage(current,pin).toString("hex")}};
const expected = plan(before,pin,next);
assert.equal(expected.slot,0x20000);
assert.equal(expected.target.elf,checkImage(next,pin).toString("hex"));
assert.throws(()=>plan(before,pin,current),/Already running/);
assert.throws(()=>plan(before,"04"+"00".repeat(64),next),/wrong owner/);
assert.throws(()=>plan({...before,owner_update:{...before.owner_update,largest_psram:next.length+63}},pin,next),/memory/);
const challenge = Buffer.concat([Buffer.from(mac,"hex"),crypto.randomBytes(32),checkImage(current,pin)]);
const peer = Buffer.alloc(43);
peer[18] = 1;
peer.set([255,255,10,0,0,1],29);
peer.writeUInt16LE(19790,35);
const rebind = sign(key,challenge,mac,current,"rebind",peer,"10.0.0.2");
const update = sign(key,challenge,mac,current,"update",next);
assert.throws(()=>sign(key,challenge,mac,current,"update",current));
assert.throws(()=>sign(key,challenge,mac,next,"update",current));
assert.throws(()=>sign(key,challenge,"020000000002",current,"update",next));
assert.throws(()=>sign(key,challenge,mac,current,"rebind",peer,"10.0.0.1"));
assert.throws(()=>sign(key,challenge,mac,current,"rebind",peer,"224.1.2.3"));
assert.throws(()=>checkImage(next,"00".repeat(65)));

const tmp = fs.mkdtempSync(path.join(require("node:os").tmpdir(),"owner-"));
try {
    const exe = path.join(tmp,"verify");
    const root = path.join(__dirname,"../main");
    execFileSync("cc",["-std=c17","-Wall","-Wextra","-Werror","-DSLZB_BOARD_U=1",
        '-DFABRIC_OWNER_KEY="'+pin+'"',"-I"+root,"-I"+path.join(__dirname,"mock"),
        "-I"+process.env.MBEDTLS_INCLUDE,path.join(root,"owner.c"),path.join(root,"ethernet_update.c"),
        path.join(__dirname,"test_owner.c"),process.env.MBEDCRYPTO_LIB,"-o",exe]);
    execFileSync(exe,[],{input:Buffer.concat([challenge,rebind,update])});
    function testRadio(dir, app, gbl) {
        const radio = path.join(tmp, "radio");
        const eui = "02000000000000ab";
        const nonce = Buffer.concat([challenge.subarray(0,38), checkImage(app,pin)]);
        const commands = ["radio","radio-check","radio-retry"].map(op => sign(key,nonce,mac,app,op,gbl,eui));
        assert.throws(()=>sign(key,nonce,mac,app,"radio",gbl,"0000000000000000"));
        assert.throws(()=>sign(key,nonce,mac,app,"radio",gbl.subarray(0,-1),eui));
        execFileSync("cc",["-std=c17","-Wall","-Wextra","-Werror","-DSLZB_BOARD_U=1",
            '-DFABRIC_OWNER_KEY="'+pin+'"',"-I"+root,"-I"+path.join(__dirname,"mock"),"-I"+dir,
            "-I"+process.env.MBEDTLS_INCLUDE,path.join(root,"owner.c"),path.join(root,"mg24.c"),
            path.join(__dirname,"test_mg24.c"),process.env.MBEDCRYPTO_LIB,"-o",radio]);
        console.log(execFileSync(radio,[],{input:Buffer.concat([nonce,...commands])}).toString().trim());
    }
    const synthetic = Buffer.alloc(32901);
    synthetic.writeUInt32LE(0x03a617eb);
    fs.writeFileSync(path.join(tmp,"mg24_image.h"), [
        'const char mg24_version[] = "SL-OPENTHREAD/synthetic; EFR32; test";',
        "const uint8_t mg24_digest[32] = {"+[...sha(synthetic)]+"};",
        "const uint8_t mg24_image[32901] = {235,23,166,3};",
        "const size_t mg24_size = sizeof(mg24_image);"
    ].join("\n"));
    testRadio(tmp,image(synthetic),synthetic);
    if (process.argv[2] === "--build-public") {
        // Disposable owner. This build must never be deployed.
        const ap = path.join(__dirname, "..");
        execFileSync("sh", [path.join(ap, "build.sh"), "u-public"], {
            env: {...process.env, FABRIC_OWNER_KEY: pin}, stdio: "inherit",
        });
        const candidate = fs.readFileSync(path.join(ap, "build-u-public/ziggurat_slzb_esp32s3_u.bin"));
        const signed = sign(key, challenge, mac, current, "update", candidate);
        execFileSync(exe, ["--image"], {input: Buffer.concat([challenge, signed])});
        if (process.env.FABRIC_MG24_SHA256) {
            testRadio(path.join(ap,"build-u-public"),candidate,
                fs.readFileSync(path.join(ap,"../../build/slzb-mg24u-rcp/slzb-mg24u-rcp-im48.gbl")));
        }
        console.log("Verified U image with disposable owner, bytes", candidate.length);
    }
    console.log("SLZB signed maintenance, expiry, replay, inactive slot and failure checks passed");
} finally {
    fs.rmSync(tmp,{recursive:true,force:true});
}
