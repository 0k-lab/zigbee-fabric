// Read-only SLZB U checks. Only use HTTP on a trusted management segment.
"use strict";
const assert = require("node:assert/strict");
const {createHash} = require("node:crypto");
const fs = require("node:fs");
const http = require("node:http");
const {isIPv4} = require("node:net");
const {setTimeout: delay} = require("node:timers/promises");
const {checkImage,privateFile} = require("./sign.cjs");
const {verify} = require("./release.cjs");

const slots = [0x20000,0x420000];
const counter = n => Number.isInteger(n) && n>=0 && n<=0xffffffff;
function router(status) {
    const {backbone:b,peers} = status;
    assert(status.schema===1 && status.role==="router" && status.started===true &&
        status.startup_block===null && b?.authenticated===true && b.rx_auth_failed===0 &&
        b.rx_malformed===0 && counter(b.tx_ok) && counter(b.rx_ok), "Router or authenticated transport unhealthy");
    assert(Array.isArray(peers) && peers.length===1 && peers[0].nwk===0 &&
        peers[0].live===true && typeof peers[0].eui64==="string" && /^[a-f0-9]{16}$/.test(peers[0].eui64), "Coordinator link unavailable");
    for (const n of [status.nwk_reserved_through,status.aps_reserved_through]) {
        assert(counter(n) && n>0, "Invalid counter reservation");
    }
    return peers[0].eui64;
}

function plan(before,pin,image) {
    const peer = router(before);
    const profile = before.release_update ? "release_update" : "owner_update";
    const old = before[profile];
    assert(old && !(before.release_update && before.owner_update) &&
        typeof old.elf_sha256==="string" && /^[a-f0-9]{64}$/.test(old.elf_sha256) && slots.includes(old.running_offset) &&
        old.running_offset===old.boot_offset, "Check maintenance profile, running ELF and boot selector");
    assert(/^04[a-f0-9]{128}$/.test(pin), "Expected P-256 public pin");
    const project = profile==="release_update";
    const target = project ? verify(pin,image) : {elf:checkImage(image,pin).toString("hex")};
    if (project) assert(typeof old.build==="string" && /^[0-9]{8}$/.test(old.build) &&
        old.build!=="00000000" && target.build>old.build, "Expected newer build");
    assert(target.elf!==old.elf_sha256, "Already running target");
    assert(counter(old.largest_psram) && old.largest_psram>=image.length+(project?32:64),
        "Insufficient contiguous update memory");
    return {profile,peer,target,slot:slots.find(n=>n!==old.running_offset)};
}

// Tolerate a lost HTTP reply and temporarily unavailable network. Never issue a PUT.
async function confirm(before,expected,read,{timeout=90000,interval=3000}={}) {
    const {profile,peer,target,slot} = expected;
    const deadline = performance.now()+timeout;
    let first, previous, reason="No reply from AP";
    for (; performance.now()<deadline; await delay(interval)) {
        const current = await read();
        if (!current) continue;
        const installed = current[profile];
        assert(installed && !(current.release_update && current.owner_update),"Unexpected maintenance profile");
        if (installed.elf_sha256===before[profile].elf_sha256) {
            assert(!previous,"Previous firmware returned");
            reason="Previous firmware still running";
            continue;
        }
        assert(installed.elf_sha256===target.elf && installed.build===target.build,
            "Unexpected firmware after update");
        assert(installed.running_offset===slot && installed.boot_offset===slot,
            "Unexpected running or selected boot slot");
        if (current.startup_block==="restoring" || (current.startup_block===null &&
            (!current.started || !current.peers?.[0]?.live))) {
            first=undefined;
            reason="Target booted, waiting for router and peer";
            continue;
        }
        assert(router(current)===peer, "Coordinator changed");
        for (const key of ["nwk_reserved_through","aps_reserved_through"]) {
            assert(current[key]>=before[key] && (!previous || current[key]>=previous[key]),
                "Counter reservation regressed");
        }
        const b=current.backbone;
        if (previous) {
            assert(b.tx_ok>=previous.backbone.tx_ok && b.rx_ok>=previous.backbone.rx_ok,
                "Transport counters restarted");
        }
        previous=current;
        if (first) {
            if (b.tx_ok>first.backbone.tx_ok && b.rx_ok>first.backbone.rx_ok &&
                current.nwk_reserved_through>before.nwk_reserved_through &&
                current.aps_reserved_through>before.aps_reserved_through) return;
        }
        first ??= current;
        reason="Target booted, waiting for new reservations and two-way traffic";
    }
    throw Error(reason);
}

function readStatus(ip,authorization,port=80) {
    return new Promise((resolve,reject)=>{
        const req=http.get({host:ip,port,path:"/v1/status",agent:false,signal:AbortSignal.timeout(3000),
            headers:{Authorization:authorization}},res=>{
            if (res.statusCode!==200) {
                res.destroy();
                return reject(Error("Status HTTP "+res.statusCode));
            }
            let body="";
            res.on("data",chunk=>{
                body+=chunk;
                if (body.length>4096) {
                    reject(Error("Oversized status"));
                    res.destroy();
                }
            });
            res.on("error",()=>resolve(null));
            res.on("end",()=>{
                try { resolve(JSON.parse(body)); } catch { reject(Error("Malformed status")); }
            });
        });
        req.on("error",()=>resolve(null));
    });
}

async function main() {
    const [op,pin,file,ip,header,record]=process.argv.slice(2);
    assert(process.argv.length===8 && ["prepare","confirm"].includes(op),
        "Expected prepare|confirm PIN IMAGE AP_IP HEADER RECORD");
    assert(isIPv4(ip) && /^(10\.|172\.(1[6-9]|2\d|3[01])\.|192\.168\.)/.test(ip),
        "Expected private AP IPv4 address");
    const auth=privateFile(header).toString().trim();
    assert(/^Authorization: Bearer [0-9a-f]{64}$/.test(auth),"Expected a private management header file");
    const read=()=>readStatus(ip,auth.slice("Authorization: ".length));
    const image=fs.readFileSync(file);
    const digest=createHash("sha256").update(image).digest("hex");
    if (op==="prepare") {
        const before=await read();
        assert(before,"No reply from AP");
        const {target,slot}=plan(before,pin,image);
        fs.writeFileSync(record,JSON.stringify({ip,before,digest}),{flag:"wx",mode:0o600});
        console.log("Preflight passed. Target",target,"slot",slot);
    } else {
        const saved=JSON.parse(privateFile(record));
        assert(saved.ip===ip,"Different AP address");
        assert(saved.digest===digest,"Different candidate");
        const expected=plan(saved.before,pin,image);
        await confirm(saved.before,expected,read);
        console.log("Confirmed target ELF, boot slot, counter advances and two-way traffic. Check endpoint state separately.");
    }
}
if (require.main===module) main().catch(err=>{
    console.error("Update unconfirmed.",err.message,"Inspect the AP before any further write.");
    process.exitCode=1;
});
module.exports={plan,confirm,readStatus};
