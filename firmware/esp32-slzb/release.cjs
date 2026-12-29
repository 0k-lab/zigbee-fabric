// Offline signing, verification and explicit install approval for SLZB U.
// Production signing keys belong on the signing host, never on an AP or in CI.
"use strict";
const crypto = require("node:crypto");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const {checkU, privateFile, publicPin} = require("./sign.cjs");

function verifier(pin) {
    assert(/^04[a-f0-9]{128}$/.test(pin), "Expected trusted project P-256 pin");
    const bytes = Buffer.from(pin, "hex");
    const jwk = {kty:"EC", crv:"P-256", x:bytes.subarray(1,33).toString("base64url"),
        y:bytes.subarray(33).toString("base64url")};
    return {key:crypto.createPublicKey({key:jwk, format:"jwk"}), dsaEncoding:"ieee-p1363"};
}

function inspect(app, pin) {
    const elf = checkU(app, "ZBF-RELEASE-U-v1:" + pin).toString("hex");
    assert(!app.includes("ZBF-U-v1:") && !app.includes("/v1/radio") && !app.includes("/v1/rebind"),
        "Owner or paired build");
    const version = app.subarray(48,63).toString("latin1");
    assert(/^zbf-u-[0-9]{8}\0$/.test(version) && version.slice(6,14) !== "00000000",
        "Expected release build number");
    return {build:version.slice(6,14), elf};
}

function verify(pin, ota) {
    const app = ota.subarray(64);
    const info = inspect(app, pin);
    assert(crypto.verify("sha256", app, verifier(pin), ota.subarray(0,64)), "Invalid project signature");
    return info;
}

function checkPair(app, fresh) {
    assert(fresh.length === 0x1000000 && fresh[0] === 0xe9 &&
        fresh.subarray(0x20000, 0x20000 + app.length).equals(app), "Different USB and OTA builds");
    for (const [start,end] of [[0x9000,0x20000],[0x20000+app.length,0x820000],[0x822000,0x1000000]]) {
        assert(fresh.subarray(start,end).every(byte => byte === 0xff), "Unexpected flash state");
    }
}

function signRelease(key, app, fresh) {
    const pin = publicPin(key);
    inspect(app, pin);
    checkPair(app, fresh);
    const sign = data => crypto.sign("sha256", data, {key, dsaEncoding:"ieee-p1363"});
    return {ota:Buffer.concat([sign(app),app]), usbSignature:sign(fresh)};
}

function verifyRelease(pin, ota, fresh, usbSignature) {
    const info = verify(pin, ota);
    checkPair(ota.subarray(64), fresh);
    assert(usbSignature.length === 64 && crypto.verify("sha256", fresh, verifier(pin), usbSignature),
        "Invalid USB image signature");
    return info;
}

function approve(pin, ota, secret, challenge, mac, elf, build) {
    const next = verify(pin, ota);
    assert(/^[0-9]{8}$/.test(build) && next.build > build && next.elf !== elf, "Expected newer release");
    assert(challenge.length === 70 && challenge.subarray(0,6).toString("hex") === mac &&
        challenge.subarray(38).toString("hex") === elf, "Wrong AP or running ELF");
    assert(/^[a-f0-9]{64}$/.test(secret), "Invalid AP update secret");
    const digest = crypto.createHash("sha256").update(ota.subarray(64)).digest();
    const tag = crypto.createHmac("sha256", Buffer.from(secret,"hex"))
        .update("ZigbeeFabric-Install-U-v1").update(challenge).update(digest).digest();
    return Buffer.concat([tag, ota]);
}

if (require.main === module) {
    const [op, ...args] = process.argv.slice(2);
    const read = file => fs.readFileSync(file);
    const write = (file, data) => fs.writeFileSync(file,data,{mode:0o600,flag:"wx"});
    if (op === "sign" && args.length === 4) {
        const [pem, app, fresh, out] = args;
        const key = crypto.createPrivateKey(privateFile(pem));
        const {ota,usbSignature} = signRelease(key,read(app),read(fresh));
        fs.mkdirSync(out,{mode:0o700});
        write(path.join(out,"slzb-u.ota"),ota);
        write(path.join(out,"fresh-u-public.bin.sig"),usbSignature);
    } else if (op === "verify" && args.length === 4) {
        const [pin, ota, fresh, sig] = args;
        console.log(verifyRelease(pin,read(ota),read(fresh),read(sig)));
    } else if (op === "approve" && args.length === 8) {
        const [pin, ota, secret, nonce, mac, elf, build, out] = args;
        write(out,approve(pin,read(ota),privateFile(secret).toString().trim(),read(nonce),mac,elf,build));
    } else {
        throw Error("Expected sign KEY APP FRESH OUTDIR, verify PIN OTA FRESH SIG or approve PIN OTA SECRET CHALLENGE MAC ELF BUILD OUT");
    }
}
module.exports = {signRelease, verifyRelease, verify, approve};
