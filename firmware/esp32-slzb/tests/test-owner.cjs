"use strict";
const crypto = require("node:crypto");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const {execFileSync} = require("node:child_process");
const {sign,publicPin,checkImage} = require("../sign.cjs");

const {privateKey:key} = crypto.generateKeyPairSync("ec",{namedCurve:"prime256v1"});
const pin = publicPin(key);
function image() {
    const data = Buffer.alloc(9000);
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
    if (process.argv[2] === "--build-public") {
        // Disposable owner. This build must never be deployed.
        const ap = path.join(__dirname, "..");
        execFileSync("sh", [path.join(ap, "build.sh"), "u-public"], {
            env: {...process.env, FABRIC_OWNER_KEY: pin}, stdio: "inherit",
        });
        const candidate = fs.readFileSync(path.join(ap, "build-u-public/ziggurat_slzb_esp32s3_u.bin"));
        const signed = sign(key, challenge, mac, current, "update", candidate);
        execFileSync(exe, ["--image"], {input: Buffer.concat([challenge, signed])});
        console.log("Verified U image with disposable owner, bytes", candidate.length);
    }
    console.log("SLZB signed maintenance, expiry, replay, inactive slot and failure checks passed");
} finally {
    fs.rmSync(tmp,{recursive:true,force:true});
}
