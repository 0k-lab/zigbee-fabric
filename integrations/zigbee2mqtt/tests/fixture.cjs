"use strict";
const assert = require("node:assert/strict");
const {WebSocketServer} = require("ws");
const {once} = require("node:events");

const identity = Buffer.from("0102030405060708", "hex");
const expected = "0x0807060504030201";
const plug = "0x1020304050607080";
const ext = [9,8,7,6,5,4,3,2];
const network = {panID: 0x1234, extendedPanID: ext, channelList: [25]};
const addr = 0x32e1;
const fabric = "ziggurat/0.1.0+fixture; POSIX-fabric; Dec 14 2026 00:00:00";
function header(cmd, tag) { return [cmd, tag & 255, tag >> 8]; }
function aps(nwk, cluster, src, dst, data, profile = src ? 260 : 0) {
    return Buffer.from([16,3,0,nwk & 255,nwk >> 8,0,0,0,0,0,profile & 255,profile >> 8,
        cluster & 255,cluster >> 8,src,dst,212,201,data.length,0,...data]);
}
function zdo(nwk, cluster, data, {rocker,dimmer,color}) {
    const prefix = [data[0],0,nwk & 255,nwk >> 8];
    switch (cluster) {
        case 2: return [...prefix,1,64,142,52,18,82,82,0,0,44,82,0,0];
        case 5: return rocker && nwk ? [...prefix,2,1,2] : [...prefix,1,1];
        case 4: return nwk === 0 ? [...prefix,10,1,4,1,8,0,0,1,0,0,0] :
            color ? [...prefix,18,data[3],4,1,13,1,0,5,0,0,4,0,6,0,8,0,0,3,0] :
            dimmer ? [...prefix,14,data[3],4,1,1,1,0,3,0,0,6,0,8,0,0] :
            [...prefix,12,data[3],4,1,81,0,0,2,0,0,6,0,0];
        case 0x32: {
            // A local active destination through AP 2, absent from the local LQI table.
            if (nwk===0) return [data[0],0,2,0,2,225,50,0,34,34,17,17,3,34,34];
            if (nwk===0x2222) return [data[0],0,1,0,1,225,50,0,225,50];
            if (nwk===addr) return [data[0],0x84];
            return [data[0],0,0,0,0];
        }
        case 0x31: {
            if (nwk===addr) return [data[0],0,2,0,2,...ext,...Array(8).fill(1),17,17,37,0,1,101,
                ...ext,...Array(8).fill(2),34,34,37,0,1,0];
            const node = nwk===0 ? [1,1,1,1,1,1,1,1,17,17,37,0,1,255] :
                nwk===0x1111 ? [128,112,96,80,64,48,32,16,225,50,37,0,1,137] : undefined;
            return node ? [data[0],0,1,0,1,...ext,...node] : [data[0],0,0,0,0];
        }
        case 0x21: case 0x22: return [data[0],0]; // bind/unbind
        default: throw Error("Unexpected ZDO " + cluster);
    }
}
function read(cluster, request, {state,rocker,dimmer,color,brightness}) {
    const response = [24,request[1],1];
    for (let i=3; i<request.length; i+=2) {
        const id=request.readUInt16LE(i);
        response.push(request[i],request[i+1]);
        if (cluster === 0 && [4,5].includes(id)) {
            const value = id === 4 ? "Lab" : color ? "5110.40" : dimmer ? "ZB-DL01" : rocker ? "lumi.switch.b2lc04" : "TS011F";
            response.push(0,66,value.length,...Buffer.from(value));
        } else if (cluster === 0 && id === 7) response.push(0,48,1);
        else if (cluster === 6 && id === 0) response.push(0,16,state);
        else if (cluster === 8 && id === 0) response.push(0,32,brightness ?? 128);
        else if (cluster === 0x300 && id === 8) response.push(0,48,color.mode);
        else if (cluster === 0x300 && id in color) response.push(0,id===0x400a?25:33,color[id]&255,color[id]>>8);
        else response.push(0x86);
    }
    return response;
}

async function fixture() {
    const server = new WebSocketServer({host:"127.0.0.1", port:0});
    await once(server, "listening");
    const lab = {url:"ws://127.0.0.1:" + server.address().port, history:[], state:0,
        inventory:Buffer.from([1,17,17,...Array(8).fill(1)]),
        close() { for (const ws of server.clients) ws.terminate(); server.close(); },
        join() { lab.ws.send(Buffer.from([32,3,0,225,50,128,112,96,80,64,48,32,16,17,17,0])); },
        report(value) { lab.ws.send(aps(addr,6,1,1,[24,122,10,0,0,16,value])); },
        timeQuery(seq,attrs) { lab.ws.send(aps(addr,10,1,1,[16,seq,0,...attrs])); }};
    server.on("headers", (headers,req)=>{
        if (lab.zcl && req.headers["x-fabric-zcl"] === "1") headers.push("X-Fabric-ZCL: 1");
    });
    server.on("connection", ws => {
        lab.ws = ws;
        ws.send(Buffer.from([0,3,0,2,1]));
        ws.on("message", bytes => {
            const cmd = bytes[0], tag = bytes.readUInt16LE(1);
            assert.equal(tag & 3,0);
            const body = bytes.subarray(3);
            const reply = (...data) => ws.send(Buffer.from([...header(cmd,tag+1),0,...data]));
            lab.history.push(cmd);
            switch (cmd) {
                case 126: return reply(1,lab.channel ?? 25,52,18,...ext,0,...identity);
                case 2: return reply(...identity);
                case 1: {
                    const revision = Buffer.from(lab.revision ?? "ziggurat/0.1.0+fixture; POSIX; Dec 15 2026 00:00:00");
                    return reply(2,revision.length,0,...revision);
                }
                case 0x7d:
                    assert.equal(body.length,0);
                    assert(lab.inventory);
                    return ws.send(Buffer.concat([Buffer.from([...header(cmd,tag+1),lab.status ?? 0]),lab.inventory]));
                case 52:
                    assert.equal(body.length,3);
                    assert.equal(body.readUInt16LE(1),0);
                    lab.permit = body[0];
                    return reply();
                case 49:
                case 50: {
                    const offset=cmd===49 ? 14 : 13;
                    assert.equal(body[0],0);
                    assert.equal(body.readUInt16LE(offset-2),body.length-offset);
                    assert.deepEqual([...body.subarray(offset-5,offset-2)],[0,30,0]);
                    if (cmd===49) {
                        lab.broadcast={id:body.readUInt16LE(1),profile:body.readUInt16LE(3),cluster:body.readUInt16LE(5),
                            src:body[7],dst:body[8],data:body.subarray(offset)};
                    } else {
                        assert.deepEqual([...body.subarray(3,5)],[4,1]);
                        assert.equal(body[7],1);
                        lab.group={id:body.readUInt16LE(1),cluster:body.readUInt16LE(5),data:body.subarray(offset)};
                    }
                    reply();
                    lab.confirmGroup = status=>ws.send(Buffer.from([...header(19,tag+3),status]));
                    if (!lab.delayGroup) lab.confirmGroup(0);
                    return;
                }
                case 48: break;
                default: throw Error("Forbidden opcode " + cmd);
            }
            const nwk = body.readUInt16LE(1), cluster = body.readUInt16LE(13);
            const src = body[15], dst = body[16], data = body.subarray(23);
            assert([0,addr].includes(nwk) || (lab.inventory && [0x31,0x32].includes(cluster)));
            assert.equal(body[20],0);
            assert.equal(data.length,body.readUInt16LE(21));
            const profile=body.readUInt16LE(11);
            if (!lab.zcl) assert.equal(profile,src ? 260 : 0);
            assert.equal(body[0],src ? 10 : 0);
            assert(lab.zcl || src === dst || (src === 1 && dst === 2 && [0,6].includes(cluster)));
            const confirm = (code,status=0) => ws.send(Buffer.from([...header(code, tag+3),status]));
            if (lab.override) return lab.override({ws,reply,confirm,nwk,cluster,src,dst,data,profile});
            // Local delivery can precede both the request response and confirmations.
            if (!src) {
                lab.history.push("zdo-" + nwk + "-" + cluster);
                ws.send(aps(nwk,cluster|0x8000,0,0,zdo(nwk,cluster,data,lab)));
                if (!nwk) ws.send(aps(nwk,cluster,0,0,data));
            } else {
                const [fc,seq,command] = data;
                lab.history.push("zcl-" + cluster + "-" + (fc & 3) + "-" + command);
                if (!(fc & 3) && command === 0) {
                    ws.send(aps(nwk,cluster,dst,src,read(cluster,data,lab)));
                    if (lab.fade && cluster===6) lab.state=0;
                }
                else if (fc===24 && cluster===10 && command===1) lab.timeResponse=data;
                else if (fc & 1 && cluster === 4 && [0,3].includes(command)) {
                    ws.send(aps(nwk,cluster,dst,src,[25,seq,command,0,data[3],data[4]]));
                } else if (fc & 1 && [8,0x300].includes(cluster)) {
                    if (cluster === 8) lab.brightness=data[3];
                    else if (command===7) Object.assign(lab.color,{mode:1,3:data.readUInt16LE(3),4:data.readUInt16LE(5)});
                    else if (command===10) Object.assign(lab.color,{mode:2,7:data.readUInt16LE(3)});
                    else assert.fail("Unsupported light command");
                    if (!(fc & 16)) ws.send(aps(nwk,cluster,dst,src,[24,seq,11,command,0]));
                } else if (fc & 1 && cluster === 6 && command <= 2) {
                    lab.lastEndpoint = dst;
                    if (!lab.stuck && !lab.fade) lab.state = command === 2 ? 1-lab.state : command;
                    if (lab.reportDelay !== undefined) {
                        const frame=aps(nwk,cluster,dst,src,[24,seq,10,0,0,16,lab.state]);
                        if (lab.reportDelay) setTimeout(()=>ws.send(frame),lab.reportDelay);
                        else ws.send(frame);
                    }
                    if (!(fc & 16)) ws.send(aps(nwk,cluster,dst,src,[24,seq,11,command,0]));
                } else if (command === 6 && !(fc & 3)) ws.send(aps(nwk,cluster,dst,src,[24,seq,7,0]));
                else if (!(fc & 16)) ws.send(aps(nwk,cluster,dst,src,[24,seq,11,command,129]));
            }
            reply(17);
            confirm(17);
            if (src) confirm(18);
        });
    });
    return lab;
}
module.exports = {fixture, expected, plug, network, aps, addr, fabric};
