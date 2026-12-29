"use strict";
const assert = require("node:assert/strict");
const crypto = require("node:crypto");
const fs = require("node:fs");
const path = require("node:path");
const {execFileSync} = require("node:child_process");
const {publicPin} = require("../sign.cjs");
const {signRelease, verifyRelease, approve} = require("../release.cjs");

const ap = path.resolve(__dirname, "..");
const tmp = fs.mkdtempSync(path.join(require("node:os").tmpdir(), "fabric-release-"));
const generate = () => crypto.generateKeyPairSync("ec", {namedCurve:"prime256v1"}).privateKey;
const key = generate(), pin = publicPin(key), other = generate();
const mac = "020000000001", running = crypto.randomBytes(32);
const challenge = Buffer.concat([Buffer.from(mac,"hex"), crypto.randomBytes(32), running]);
const secret = crypto.randomBytes(32);
const host = path.join(tmp, "verify");
const root = path.join(ap, "main");
const sha = data => crypto.createHash("sha256").update(data).digest();
const check = (body, valid) => execFileSync(host, [], {
    input:Buffer.concat([Buffer.of(Number(valid)), challenge, secret, body]),
});
const authorize = (ota, build="00000001") =>
    approve(pin,ota,secret.toString("hex"),challenge,mac,running.toString("hex"),build);

async function test() {
    execFileSync("cc", ["-std=c17","-Wall","-Wextra","-Werror","-DSLZB_BOARD_U=1",
        '-DFABRIC_RELEASE_KEY="'+pin+'"','-DFABRIC_RELEASE_BUILD="00000001"',
        "-I"+root,"-I"+process.env.MBEDTLS_INCLUDE,path.join(root,"owner.c"),
        path.join(__dirname,"test_release.c"),process.env.MBEDCRYPTO_LIB,"-o",host]);

    const app = Buffer.alloc(9000);
    app.set([0xe9,6,2,0x4f]);
    app[12] = 9;
    app[23] = 1;
    app.writeUInt32LE(0xabcd5432,32);
    app.write("zbf-u-00000002",48);
    app.write("ziggurat_slzb_esp32s3_u",80);
    app.set(crypto.randomBytes(32),176);
    app.write("ZBF-RELEASE-U-v1:"+pin,1024);
    app.set(sha(app.subarray(0,-32)),app.length-32);
    const fresh = Buffer.alloc(0x1000000,0xff);
    fresh[0] = 0xe9;
    fresh.set(app,0x20000);
    const {ota,usbSignature} = signRelease(key,app,fresh);
    verifyRelease(pin,ota,fresh,usbSignature);
    await require("./check-update.cjs")(pin,ota,running.toString("hex"));
    assert.throws(()=>signRelease(other,app,fresh));
    assert.throws(()=>verifyRelease(publicPin(other),ota,fresh,usbSignature));
    fresh[1024] ^= 1;
    assert.throws(()=>verifyRelease(pin,ota,fresh,usbSignature));
    assert.throws(()=>authorize(ota,"00000002"));
    assert.throws(()=>authorize(ota,"00000003"));
    assert.throws(()=>approve(pin,ota,secret.toString("hex"),challenge,"020000000002",running.toString("hex"),"00000001"));
    const request = authorize(ota);
    check(request,true);
    // Genuine operator approval must not authorize another signing key.
    crypto.sign("sha256",app,{key:other,dsaEncoding:"ieee-p1363"}).copy(request,32);
    check(request,false);
    // Both proofs valid, but the simulated board already has this build number.
    app.write("00000001",54);
    app.set(sha(app.subarray(0,-32)),app.length-32);
    fresh.set(app,0x20000);
    check(authorize(signRelease(key,app,fresh).ota,"00000000"),false);

    if (process.argv[2] === "--build-public") {
        const env = {...process.env,FABRIC_RELEASE_KEY:pin,FABRIC_RELEASE_BUILD:"00000002"};
        const run = (command, args) => execFileSync(command,args,{env,stdio:"inherit",cwd:path.resolve(ap,"../..")});
        run("sh",[path.join(ap,"build.sh"),"u-public"]);
        run("python",[path.join(ap,"fresh-image.py")]);
        const dir = path.join(ap,"build-u-public");
        const image = fs.readFileSync(path.join(dir,"ziggurat_slzb_esp32s3_u.bin"));
        const usb = fs.readFileSync(path.join(dir,"fresh-u-public.bin"));
        const signed = signRelease(key,image,usb);
        check(authorize(signed.ota),true);
        await require("./check-update.cjs")(pin,signed.ota,running.toString("hex"));
        fs.writeFileSync(path.join(tmp,"slzb-u.ota"),signed.ota);
        fs.writeFileSync(path.join(tmp,"fresh-u-public.bin.sig"),signed.usbSignature);
        run("python",["tools/package-slzb-u.py","--signed",pin,tmp]);
        const archive = path.join(tmp,"zigbee-fabric-slzb-06mg24u.tar.gz");
        const members = execFileSync("tar",["-tzf",archive],{encoding:"utf8"}).split("\n");
        assert(members.includes("zigbee-fabric-slzb-06mg24u/slzb-u.ota"));
        assert(members.includes("zigbee-fabric-slzb-06mg24u/check-update.cjs"));
        assert(members.includes("zigbee-fabric-slzb-06mg24u/fresh-u-public.bin.sig"));
        assert(!members.some(file=>/\.(pem|key|gbl)$/.test(file)));
    }
    console.log("SLZB project signatures, AP consent, expiry, replay and version checks passed");
}
test().finally(()=>fs.rmSync(tmp,{recursive:true,force:true}));
