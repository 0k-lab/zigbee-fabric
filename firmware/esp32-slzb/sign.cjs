// Offline only. No network access, bearer token or Zigbee secrets.
"use strict";
const fs = require("node:fs");
const crypto = require("node:crypto");
const assert = require("node:assert/strict");
const {isIPv4} = require("node:net");
const sha = data => crypto.createHash("sha256").update(data).digest();

function publicPin(key) {
    const jwk = crypto.createPublicKey(key).export({format:"jwk"});
    assert.equal(jwk.crv, "P-256");
    return Buffer.concat([Buffer.of(4), Buffer.from(jwk.x,"base64url"),
        Buffer.from(jwk.y,"base64url")]).toString("hex");
}

function checkU(data, marker) {
    assert(data.length >= 320 && data.length <= 1536*1024 && data[0] === 0xe9 &&
        data[3] >> 4 === 4 && data.readUInt16LE(12) === 9 && data[23] === 1 &&
        data.readUInt32LE(32) === 0xabcd5432 &&
        data.subarray(80,104).equals(Buffer.from("ziggurat_slzb_esp32s3_u\0")) &&
        data.includes(Buffer.from(marker + "\0")) &&
        sha(data.subarray(0,-32)).equals(data.subarray(-32)), "Invalid U image or wrong owner pin");
    return data.subarray(176,208);
}

function checkImage(data, pin) {
    return checkU(data, "ZBF-U-v1:" + pin);
}

function sign(key, challenge, mac, current, operation, input, address) {
    const pin = publicPin(key);
    assert(/^[0-9a-f]{12}$/.test(mac) && challenge.length === 70 &&
        challenge.subarray(0,6).toString("hex") === mac &&
        checkImage(current,pin).equals(challenge.subarray(38)), "Wrong AP or current firmware");
    let op, payload, body;
    if (operation === "update") {
        assert(!address && !checkImage(input,pin).equals(challenge.subarray(38)), "Unchanged image");
        op = 1;
        payload = Buffer.concat([Buffer.alloc(4),sha(input)]);
        payload.writeUInt32LE(input.length);
        body = input;
    } else if (["radio", "radio-check", "radio-retry"].includes(operation)) {
        assert(/^[0-9a-f]{16}$/.test(address) && !/^(0{16}|f{16})$/.test(address), "Expected radio EUI");
        assert(input.length >= 64 && input.length <= 256*1024 && input.readUInt32LE() === 0x03a617eb &&
            current.includes(input) && current.includes(sha(input)), "Expected the GBL embedded in the current S3 app");
        op = 3;
        const action = {radio:1, "radio-check":2, "radio-retry":3}[operation];
        payload = body = Buffer.concat([Buffer.of(action),Buffer.from(address,"hex"),sha(input)]);
    } else {
        assert(operation === "rebind" && input.length === 43 && input.readUInt16LE(16) === 0 &&
            input[18] === 1 && input.readUInt16LE(35) === 19790 && isIPv4(address), "Invalid peer or IP");
        const ip = Buffer.from(address.split(".").map(Number));
        assert(ip[3] > 0 && ip[3] < 255 && !ip.equals(input.subarray(31,35)) &&
            (ip[0] === 10 || (ip[0] === 172 && ip[1] >= 16 && ip[1] <= 31) ||
            (ip[0] === 192 && ip[1] === 168)), "Expected a different private IPv4 host");
        op = 2;
        payload = body = Buffer.concat([input,ip]);
    }
    const message = Buffer.concat([Buffer.from("ZigbeeFabric-SLZB-U-v1"),Buffer.of(op),challenge,payload]);
    return Buffer.concat([crypto.sign("sha256",message,{key,dsaEncoding:"ieee-p1363"}),body]);
}

function privateFile(path) {
    const meta = fs.lstatSync(path);
    assert(meta.isFile() && meta.uid === process.getuid() && !(meta.mode & 0o077), "Private key permissions");
    return fs.readFileSync(path);
}

if (require.main === module) {
    const [op,path,challenge,mac,current,input,out,address] = process.argv.slice(2);
    const key = crypto.createPrivateKey(privateFile(path));
    if (op === "pin") {
        console.log(publicPin(key));
    } else {
        const body = sign(key,fs.readFileSync(challenge),mac,fs.readFileSync(current),op,
            fs.readFileSync(input),address);
        fs.writeFileSync(out,body,{mode:0o600,flag:"wx"});
    }
}
module.exports = {sign,publicPin,checkImage,checkU,privateFile};
