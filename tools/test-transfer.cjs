// Only run via test-transfer.sh. Synthetic PAN and two UDP peers on Linux lo.
"use strict";
const assert = require("node:assert/strict");
const fs = require("node:fs");
const {execFileSync, spawn} = require("node:child_process");
const {once} = require("node:events");
const {createSocket} = require("node:dgram");
const {createHmac,createCipheriv,createDecipheriv} = require("node:crypto");
const {setTimeout: delay} = require("node:timers/promises");
const WebSocket = require("ws");
const tc = "0200000000000001", local = "10.1.2.3", root = "fixture";
const port = 19790;
const peers = ["0200000000000002","0200000000000003"].map((id,i)=>({
    id, ip:"10.1.2."+(4+i), path:root+"/"+id+"/linux.state", socket:createSocket("udp4"),
}));
const old = ["ziggurat","--fabric",root,"--coordinator-eui",tc,"--zloe-security","psk",
    "--zloe-port","19790","--listen","127.0.0.1:19999"];
const host = ["fabric-coordinator","serve-lan",root,tc,local,"19999"];
const transfer = ["fabric-coordinator","transfer",root,tc,local];
const read = file=>fs.readFileSync(root+"/"+file);
const write = (file,data)=>fs.writeFileSync(root+"/"+file,data,{mode:0o600});
function run([bin,...args]) {
    return execFileSync(bin,args,{timeout:3000,stdio:"pipe"});
}
function reject(cmd) {
    assert.throws(()=>run(cmd),e=>e.status===1);
}
function hmac(key,bytes) {
    return createHmac("sha256",key).update(bytes).digest();
}

function fixture() {
    process.umask(0o077);
    assert(process.getuid()!==0 && !fs.existsSync(root));
    for (const [i,p] of peers.entries()) {
        run(["zloe-provision","--fabric",root,"--output",root+"/"+p.id,"--channel","25",
            "--coordinator-eui",tc,"--coordinator-ip",local,"--router-eui",p.id,"--router-nwk","100"+i]);
    }
    write("aps.txt","v1\n"+peers.map(p=>p.id+" "+p.ip+":"+port+"\n").join(""));
    // Seed simulated prior traffic before either process owns the PAN.
    const snapshot = read("coordinator.snapshot");
    assert.equal(snapshot.length,95);
    snapshot.writeUInt16LE(peers.length,93);
    const replay = peers.map(p=>{
        const eui=Buffer.from(p.id,"hex").reverse();
        const state=fs.readFileSync(p.path);
        state.writeBigUInt64BE(4096n,40);
        state.writeBigUInt64BE(state.readBigUInt64BE(32)|(1n<<63n),48);
        state.writeBigUInt64BE(1n,56);
        fs.writeFileSync(p.path,state);
        fs.writeFileSync(p.path+".floor",hmac(state.subarray(0,32),
            Buffer.concat([Buffer.from("ZLS2 floor v1"),eui,state.subarray(32)])));
        return Buffer.concat([eui,Buffer.from([1,0,0,0])]);
    });
    write("coordinator.snapshot",Buffer.concat([snapshot,...replay]));
}

async function start([bin,...args]) {
    const child=spawn(bin,args,{stdio:["ignore","pipe","inherit"]});
    let output="";
    child.stdout.on("data",data=>output+=data);
    for (let i=0;i<300;i++) {
        assert.equal(child.exitCode,null,"server exited during startup");
        const socket=new WebSocket("ws://127.0.0.1:19999");
        try {
            const [msg]=await once(socket,"message");
            assert.deepEqual(msg,Buffer.from([0,3,0,2,1]));
            const stop=async (signal="SIGTERM")=>{
                const exited=once(child,"exit");
                child.kill(signal);
                assert.deepEqual(await exited,signal==="SIGTERM"?[0,null]:[null,signal]);
                socket.terminate();
            };
            return {socket,stop,output};
        } catch(err) {
            if (err.code!=="ECONNREFUSED") throw err;
            await delay(60);
        }
    }
    throw Error("coordinator not ready");
}

// Independent ZLS2 AES-GCM check. Send a transport probe with no Zigbee payload.
async function probe(p,other,previous) {
    const state=fs.readFileSync(p.path);
    const key=state.subarray(0,32);
    const h=Buffer.alloc(23);
    h.write("ZLS2"); h[4]=2; state.copy(h,5,48,56);
    const counter=state.readBigUInt64BE(56)+1n;
    h.writeBigUInt64BE(counter,13); h.writeUInt16BE(1,21);
    const crypt=(fn,header)=>fn("aes-256-gcm",hmac(key,header.subarray(0,13)),
        Buffer.concat([Buffer.alloc(4),header.subarray(13,21)])).setAAD(header.subarray(0,23));
    const cipher=crypt(createCipheriv,h);
    const wire=Buffer.concat([h,cipher.update(Buffer.of(0)),cipher.final(),cipher.getAuthTag()]);
    other.socket.send(wire,port,local);
    const bad=Buffer.from(wire); bad[bad.length-1]^=1;
    p.socket.send(bad,port,local);
    await delay(150);
    assert.equal(fs.readFileSync(p.path).readBigUInt64BE(56),counter-1n);
    p.socket.send(wire,port,local);
    for (let i=0;i<50 && fs.readFileSync(p.path).readBigUInt64BE(56)!==counter;i++) await delay(20);
    assert.equal(fs.readFileSync(p.path).readBigUInt64BE(56),counter);
    p.socket.on("message",(data,from)=>{
        assert.equal(from.address,local);
        assert.equal(from.port,port);
        const decipher=crypt(createDecipheriv,data).setAuthTag(data.subarray(-16));
        const plain=Buffer.concat([decipher.update(data.subarray(23,-16)),decipher.final()]);
        assert.equal(plain.length,data.readUInt16BE(21));
        const sent=data.readBigUInt64BE(13);
        assert(sent>previous.readBigUInt64BE(40) && sent<=fs.readFileSync(p.path).readBigUInt64BE(40));
        p.last=sent;
    });
}

async function test() {
    fixture();
    reject(transfer); // unsealed
    const pilot=await start(old);
    reject(transfer); // active
    await pilot.stop();
    const check=["fabric-coordinator","check-lan",root,tc,local];
    run(check);
    reject([...check.slice(0,-1),peers[0].ip]);
    const seal=read("coordinator.final");
    write("coordinator.final",Buffer.alloc(32));
    reject(transfer);
    write("coordinator.final",seal);
    const floor=read("coordinator.floor");
    write("coordinator.floor",tc+" 1 1\n");
    reject(transfer);
    write("coordinator.floor",floor);
    assert(!fs.existsSync(root+"/pan.state"));
    const sessions=peers.map(p=>fs.readFileSync(p.path));
    // Simulate a failed first write after fencing. Neither owner can boot.
    fs.mkdirSync(root+"/pan.state.next");
    reject(transfer);
    assert(fs.existsSync(root+"/coordinator.retired"));
    reject(old);
    // Even a stray copy of the old checkpoint cannot re-enable the pilot.
    write("coordinator.snapshot",read("coordinator.retired"));
    reject(old);
    assert.deepEqual(read("coordinator.final"),seal);
    fs.unlinkSync(root+"/coordinator.snapshot");
    reject(host);
    fs.rmdirSync(root+"/pan.state.next");
    run(transfer);
    assert.deepEqual(peers.map(p=>fs.readFileSync(p.path)),sessions);
    reject(transfer);
    reject(old);
    reject(["fabric-coordinator","run",root,"19790"]);
    let server=await start(host);
    assert.match(server.output,/Ready 10\.1\.2\.3:19790 ap_count=2/);
    reject(host);
    const browser=new WebSocket("ws://127.0.0.1:19999",{origin:"https://example.org"});
    await assert.rejects(once(browser,"open"),/403/);
    for(const p of peers) {
        p.socket.bind(port,p.ip);
        await once(p.socket,"listening");
    }
    async function checkTransport(previous) {
        for (const [i,p] of peers.entries()) {
            p.last=null;
            await probe(p,peers[1-i],previous[i]);
        }
        // Authenticated UDP alone gives no Zigbee route for key delivery.
        const cold=once(server.socket,"message");
        server.socket.send(Buffer.from([0x34,4,0,60,0,0]));
        assert.deepEqual((await cold)[0],Buffer.from([0x34,5,0,0x24]));
        const reply=once(server.socket,"message");
        server.socket.send(Buffer.from([0x34,4,0,0,0,0]));
        assert.deepEqual((await reply)[0],Buffer.from([0x34,5,0,0]));
        await delay(1000);
        assert(peers.every(p=>p.last));
        for(const p of peers) p.socket.removeAllListeners("message");
    }
    await checkTransport(sessions);
    const inventory=read("aps.txt").toString();
    async function refresh(text,count) {
        write("aps.next",text);
        fs.renameSync(root+"/aps.next",root+"/aps.txt");
        await delay(1400);
        const msg=once(server.socket,"message");
        server.socket.send(Buffer.from([0x7d,12,0]));
        const [frame]=await msg;
        assert.deepEqual([...frame.subarray(0,5)],[0x7d,13,0,0,1]);
        assert.equal(frame.length,5+count*10);
    }
    await refresh("invalid\n",2);
    await refresh(inventory.split("\n").slice(0,2).join("\n")+"\n",1);
    await refresh(inventory,2);
    const group=Buffer.from([0x32,8,0,0,1,0,4,1,6,0,1,0,30,0,3,0,17,1,1]);
    const result=[];
    server.socket.on("message",frame=>{
        if (frame.readUInt16LE(1)>>2===2) result.push([...frame]);
    });
    server.socket.send(group);
    for (let i=0;i<100 && result.length<2;i++) await delay(50);
    assert.deepEqual(result,[[0x32,9,0,0],[0x13,11,0,0]]);
    const initial=server;
    await server.stop("SIGKILL");
    const before=peers.map(p=>fs.readFileSync(p.path));
    server=await start(host);
    await checkTransport(before);
    for(const p of peers) p.socket.close();

    const latest=server;
    const limits=s=>[...s.output.matchAll(/(?:nwk|aps)_tx=(\d+)/g)].map(m=>Number(m[1]));
    assert.equal(limits(latest).length,2);
    assert(limits(latest).every((n,i)=>n>limits(initial)[i]));
    await server.stop();
    reject(transfer);
    console.log("Sealed handover, two authenticated UDP peers, restart",limits(initial),"->",limits(latest));
}
test().catch(e=>{console.error(e);process.exit(1);});
