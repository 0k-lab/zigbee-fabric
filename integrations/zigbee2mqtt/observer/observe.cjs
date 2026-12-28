// Private lab observer. Records evidence, never infers failure from a quiet endpoint.
"use strict";
const assert = require("node:assert/strict");
const fs = require("node:fs");
const {createHash} = require("node:crypto");
const timers = require("node:timers/promises");

async function table(adapter,nwk,cluster,expired=()=>false) {
    const field = cluster===0x31 ? "neighborTableEntries" : "routingTableEntries";
    const rows=[];
    let total;
    do {
        if (expired()) throw Error("Observation ended");
        const [status,page]=await adapter.sendZdo(undefined,nwk,cluster,Buffer.from([0,rows.length]),false);
        if (status!==0) throw Object.assign(Error("ZDO status "+status),{zdoStatus:status});
        total ??= page[field];
        assert.equal(page[field],total,"size_changed");
        assert.equal(page.startIndex,rows.length,"page_index");
        assert(page.entryList.length || !total,"empty_page");
        rows.push(...page.entryList);
        assert(rows.length<=total && total<=255,"size_invalid");
    } while (rows.length<total);
    const addresses = rows.map(r=>cluster===0x31?r.nwkAddress:r.destinationAddress);
    assert.equal(new Set(addresses).size,rows.length,"duplicate_address");
    return rows;
}

// Header classification only. A report carries no proof of which AP
// forwarded it, and a Read Attributes Response can contain a ZCL error.
function frameKind(header) {
    if (!header) return "unknown";
    if (!header.isGlobal || header.frameControl.manufacturerSpecific) return "other";
    switch (header.commandIdentifier) {
        case 1: return "read_response";
        case 10: return "report";
        case 11: return "default_response";
        default: return "other";
    }
}

function apName(ieee) {
    return "ap_"+createHash("sha256").update(ieee).digest("hex").slice(0,16);
}

class Observer {
    constructor(write,aliases=new Map(),infrastructure=[],pan) {
        this.write=write;
        this.pan=pan;
        this.devices=[];
        const ids=new Set(["smhub","slzb","coordinator","unknown"]);
        for (const [ieee,id] of aliases) {
            assert(/^0x[0-9a-f]{16}$/.test(ieee) && typeof id==="string" &&
                /^[a-z][a-z0-9_-]{0,23}$/.test(id) && !ids.has(id));
            ids.add(id);
        }
        this.ids=ids;
        this.aliases=aliases;
        this.infrastructure=new Set(infrastructure);
        this.points=new Map([[0,"coordinator"]]);
        this.routes=new Map();
        this.version=0;
        this.unknownFrames=0;
    }
    async refreshPoints(adapter) {
        const inventory=await adapter.refreshAccessPoints();
        if (this.inventory===inventory) return;
        const points=new Map([[0,"coordinator"]]);
        const names=new Set();
        for (const [nwk,ieee] of inventory) {
            // Stable across address changes and process restarts, without
            // copying infrastructure EUIs to the event journal.
            const name=apName(ieee);
            assert(!names.has(name) && !this.ids.has(name));
            names.add(name);
            points.set(nwk,name);
            this.infrastructure.add(ieee);
        }
        for (const d of this.devices) {
            if (points.has(d.nwk) || this.infrastructure.has(d.ieee)) {
                this.write("address_conflict",{id:d.id});
                d.nwk=null;
            }
            d.parent=null;
            d.missing=0;
        }
        this.devices=this.devices.filter(d=>!this.infrastructure.has(d.ieee));
        this.points=points;
        this.inventory=inventory;
        this.version++;
    }
    identify(ieee,nwk,router,source) {
        if (!Number.isInteger(nwk) || nwk<=0 || nwk>=0xfff8 || this.points.has(nwk) ||
            typeof ieee!=="string" || !/^0x[0-9a-f]{16}$/.test(ieee) ||
            this.infrastructure.has(ieee) || ieee==="0x0000000000000000") return;
        let d=this.devices.find(d=>d.ieee===ieee);
        const previous=this.devices.find(d=>d.nwk===nwk);
        // A cached neighbor must never undo a leave, address move or newer join.
        if (source==="table" && ((d && d.nwk!==nwk) || (previous && previous!==d))) return;
        if (previous && previous!==d) {
            previous.nwk=null;
            previous.parent=null;
            this.version++;
            this.write("address_conflict",{id:previous.id});
        }
        if (ieee==="0xffffffffffffffff") return;
        if (!d) {
            let n=this.aliases.size+1;
            while (this.ids.has("device_"+n)) n++;
            const id=this.aliases.get(ieee) ?? "device_"+n;
            this.ids.add(id);
            this.aliases.set(ieee,id);
            d={id,ieee,nwk,router,joins:0,leaves:0,frames:0,changes:0,missing:0,absences:0,
                firstSeen:Date.now(),announcements:0};
            this.devices.push(d);
            this.version++;
            this.write("discovered",{id,source,router});
        }
        if (d.nwk!==nwk) {
            d.nwk=nwk;
            d.parent=null;
            d.missing=0;
            this.version++;
            this.write("address_update",{id:d.id});
        }
        if (typeof router==="boolean" && d.router!==router && (d.router==null || source!=="table")) {
            d.router=router;
            this.version++;
            this.write("role",{id:d.id,router});
        }
        return d;
    }
    point(nwk) {
        return this.points.get(nwk) ??
            this.devices.find(d=>d.nwk===nwk && d.router)?.id ?? "unknown";
    }
    attach(adapter) {
        // A secured NWK arrival precedes APS deduplication. Never attach the
        // last arrival to a later ZCL event, even if its address is identical.
        adapter.on("fabricIngress",({ap,address,source,sequence,kind,endpoint,clusterID,observedAt})=>{
            const d=this.devices.find(d=>d.nwk===address && (!source || d.ieee===source));
            this.write("ingress",{point:apName(ap),id:d?.id ?? null,
                matchedBy:d ? (source ? "ieee" : "nwk") : null,sequence,kind,endpoint,clusterID,observedAt});
        });
        adapter.on("labJoin",({ieeeAddr,networkAddress,parent,type})=>{
            const router=type===1 ? true : type===2 ? false : null;
            const d=this.identify(ieeeAddr,networkAddress,router,"join");
            if (!d) return;
            d.joins++;
            d.missing=0;
            this.version++;
            d.parent=null;
            this.write("join_or_rejoin",{id:d.id,via:this.point(parent)});
        });
        adapter.on("zdoResponse",(cluster,[status,row])=>{
            if (cluster!==0x13 || status!==0 || !row) return;
            const d=this.identify(row.eui64,row.nwkAddress,row.capabilities.deviceType===1,"announce");
            if (!d) return;
            d.announcements++;
            this.write("announcement",{id:d.id});
        });
        adapter.on("labLeave",({ieeeAddr,networkAddress,reason,rejoin})=>{
            const d=this.devices.find(d=>d.nwk===networkAddress && d.ieee===ieeeAddr);
            if (!d) return;
            this.version++;
            d.leaves++;
            d.leftAt=Date.now();
            d.nwk=null;
            d.parent=null;
            this.write("leave",{id:d.id,reason,rejoin});
        });
        adapter.on("zclPayload",({address,endpoint,clusterID,header})=>{
            const d=this.devices.find(d=>d.nwk===address);
            if (!d) {
                if (!this.points.has(address)) this.unknownFrames++;
                return;
            }
            d.frames++;
            d.lastFrame=Date.now();
            if (d.leftAt!==undefined) {
                this.write("first_frame_after_leave",{id:d.id,ms:d.lastFrame-d.leftAt});
                delete d.leftAt;
            }
            this.write("frame",{id:d.id,endpoint,clusterID,kind:frameKind(header)});
        });
    }
    gap(ms) {
        this.routes.clear();
        for (const d of this.devices) d.missing=0;
        this.write("gap",{ms});
    }
    async sample(adapter,expired=()=>false,signal) {
        const previous=this.routes;
        this.routes=new Map();
        await this.refreshPoints(adapter);
        const points=this.points;
        this.write("access_points",{points:[...points.values()].filter(id=>id!=="coordinator")});
        const sources=[...points,...this.devices
            .filter(d=>d.router && d.nwk!==null).map(d=>[d.nwk,d.id])];
        const queried=new Set(sources.map(([address])=>address));
        const tables=[];
        const stats={attempted:0,firstFailures:0,timeouts:0,retries:0,recovered:0};
        const retries=[];
        let stable=true, index=0;
        // Serialize table reads. Use the backoff to survey other sources,
        // picking up a due retry between tables, never between pages.
        while (index<sources.length || retries.length) {
            if (!adapter.ready || expired()) return;
            const retry=retries.length>0 && (index===sources.length || retries[0].due<=performance.now());
            let source;
            if (retry) {
                const pending=retries.shift();
                source=pending.source;
                const wait=pending.due-performance.now();
                if (wait>0) {
                    try { await timers.setTimeout(wait,undefined,{signal}); }
                    catch (error) { if (signal?.aborted) return; throw error; }
                }
                if (!adapter.ready || expired()) return;
                await this.refreshPoints(adapter);
                if (this.points!==points) {
                    this.write("gap",{reason:"inventory_changed"});
                    return;
                }
            } else source=sources[index++];
            const [nwk,point]=source;
            if (!adapter.ready || expired()) return;
            if (this.point(nwk)!==point) {stable=false;continue;}
            const started=Date.now(),version=this.version;
            const attempt=retry ? 2 : 1;
            if (retry) stats.retries++;
            else stats.attempted++;
            let rows;
            try {
                rows=await table(adapter,nwk,0x31,()=>expired() || this.point(nwk)!==point);
                if (this.pan) rows=rows.filter(r=>r.extendedPanId?.length===8 &&
                    this.pan.every((b,i)=>b===r.extendedPanId[i]));
            } catch (error) {
                if (!adapter.ready || expired()) {
                    this.write("gap",{point});
                    return;
                }
                const timeout=error.code==="ETIMEDOUT";
                if (!retry) {
                    stats.firstFailures++;
                    if (timeout) stats.timeouts++;
                    this.write("table_first_failure",{point,timeout,ms:Date.now()-started});
                    // Address zero is the local coordinator. Never retry it,
                    // a malformed response, a rejected command or a write.
                    if (nwk && timeout && this.point(nwk)===point) {
                        retries.push({source,due:performance.now()+10000});
                        continue;
                    }
                }
                this.write("table_unavailable",{point,attempt,timeout});
                continue;
            }
            if (this.version!==version) {stable=false;continue;}
            if (retry) stats.recovered++;
            tables.push({point,rows});
            this.write("table",{point,attempt,ms:Date.now()-started});
            for (const r of rows) {
                if (r.relationship===4 || ![1,2].includes(r.deviceType)) continue;
                const d=this.identify(r.eui64,r.nwkAddress,r.deviceType===1,"table");
                // Extend this same sweep to newly discovered routers only once.
                if (d?.router && !queried.has(d.nwk)) {
                    queried.add(d.nwk);
                    sources.push([d.nwk,d.id]);
                }
            }
        }
        if (!adapter.ready || expired()) return;
        this.write("table_stats",stats);
        const version=this.version;
        let routes;
        // Each local Mgmt_Rtg page is built from the current routing table.
        // A route can expire between pages. Restart from zero once and never
        // combine attempts or issue a radio probe for this recovery.
        for (let attempt=1;attempt<=2;attempt++) {
            if (!adapter.ready || expired()) return;
            const started=Date.now();
            try {
                routes=await table(adapter,0,0x32,expired);
                this.write("routes_read",{attempt,entries:routes.length,ms:Date.now()-started});
                break;
            } catch (error) {
                if (!adapter.ready || expired()) return;
                const reason=error instanceof assert.AssertionError ? error.message.split("\n",1)[0] :
                    error.zdoStatus!==undefined ? "status" : error.code==="ETIMEDOUT" ? "timeout" : "request";
                const retry=attempt===1 && this.version===version;
                this.write(retry?"routes_retry":"routes_unavailable",
                    {attempt,reason,command:error.command,status:error.zdoStatus??error.status,ms:Date.now()-started});
                if (!retry) break;
                await timers.setTimeout(100);
                if (this.version!==version) {
                    this.write("routes_unavailable",{attempt,reason:"identity_changed"});
                    break;
                }
            }
        }
        if (!adapter.ready || expired()) return;
        await this.refreshPoints(adapter);
        if (this.points!==points) {
            this.write("gap",{reason:"inventory_changed"});
            return;
        }
        // A short address can be reassigned while the routing table is in flight.
        // A failed route query does not invalidate good child-table evidence.
        if (this.version!==version) routes=undefined;
        const reported=new Set(tables.map(t=>t.point));
        const consistent=stable && this.version===version;
        const complete=consistent && reported.size===sources.length;
        this.write("neighbor_coverage",{expected:sources.length,received:reported.size,
            missing:sources.filter(([,id])=>!reported.has(id)).map(([,id])=>id),complete});
        const comparable=this.routeVersion===this.version;
        this.routeVersion=this.version;
        for (const d of this.devices) {
            const children=[];
            for (const {point,rows} of tables) {
                if (point==="coordinator") continue; // no local RF
                const row=rows.find(r=>r.nwkAddress===d.nwk && r.eui64===d.ieee);
                if (row) {
                    this.write("neighbor",{id:d.id,point,lqi:row.lqi,relationship:row.relationship});
                    if (row.relationship===1 && row.deviceType===2) children.push(point);
                }
            }
            const route=routes?.find(r=>r.destinationAddress===d.nwk && r.status==="ACTIVE");
            const hop=route ? this.point(route.nextHopAddress) : "unknown";
            const routeStatus=!routes || d.nwk===null ? "unavailable" :
                !route ? "no_active_route" : hop==="unknown" ? "unknown_hop" : "active";
            // The local route table is independent of remote neighbor reads.
            // Compare consecutive valid routes under the same address map.
            if (d.router && hop!=="unknown" && hop!=="coordinator") {
                const from=previous.get(d.id);
                if (comparable && from && from!==hop)
                    this.write("route_change",{id:d.id,from,to:hop});
                this.routes.set(d.id,hop);
            }
            // Positive rows remain useful during partial sweeps. Never infer
            // absence or a move from a missing table (including a prior parent).
            const observedParent=consistent && d.router===false && children.length===1 ? children[0] : null;
            const parent=complete ? observedParent : null;
            const neighborStatus=!consistent ? "unknown" : d.router ?
                (reported.has(d.id) ? "reported" : "unavailable") :
                children.length>1 ? "ambiguous" : observedParent ? "observed" :
                (complete && d.router===false && d.nwk!==null ? "missing" : "unknown");
            // Only two consecutive complete negative observations open an absence.
            // A table absence alone says nothing about exact radio downtime.
            if (parent && d.absentSince!==undefined) {
                this.write("child_visible_again",{id:d.id,ms:Date.now()-d.absentSince});
                delete d.absentSince;
            }
            if (d.lastParent && complete && !children.length && d.nwk!==null) {
                if (++d.missing===1) d.firstMiss=Date.now();
                if (d.missing===2 && d.absentSince===undefined) {
                    d.absentSince=d.firstMiss;
                    d.absences++;
                    this.write("child_missing",{id:d.id,since:d.firstMiss});
                }
            } else d.missing=0;
            if (parent && d.lastParent && d.lastParent!==parent) {
                d.changes++;
                this.write("parent_change",{id:d.id,from:d.lastParent,to:parent});
            }
            if (parent) d.lastParent=parent;
            d.parent=parent;
            this.write("snapshot",{id:d.id,parent,observedParent,neighborStatus,children,hop,routeStatus,complete});
        }
    }
    summary() {
        this.write("coverage",{devices:this.devices.length,unknownFrames:this.unknownFrames});
        for (const {ieee,nwk,missing,firstMiss,leftAt,absentSince,...stats} of this.devices)
            this.write("summary",stats);
    }
}

async function observe({network,coordinator,slzb,seconds},write,aliases,local=false) {
    assert(Number.isInteger(seconds) && seconds>=1 && seconds<=86400);
    process.env.ZIGGURAT_EXPECTED_IEEE=coordinator;
    process.env.ZIGGURAT_TEST_WRITES="0";
    delete process.env.ZIGGURAT_ZCL;
    delete process.env.ZIGGURAT_BENCH_TARGETS;
    const monitor=new Observer(write,aliases,[coordinator,slzb],network.extendedPanID);
    const stop=Date.now()+1000*seconds;
    const {Adapter} = require("./node_modules/zigbee-herdsman/dist/adapter/adapter.js");
    const adapter=await Adapter.create({...network,networkKey:Array(16).fill(0)},
        {adapter:"ziggurat",path:local?"ws://127.0.0.1:9999":"ws://127.0.0.1:19999"},"",{});
    const controller=new AbortController();
    const cancel=()=>controller.abort();
    process.once("SIGTERM",cancel);
    process.once("SIGINT",cancel);
    adapter.once("disconnected",()=>{write("gap",{});cancel();});
    try {
        monitor.attach(adapter);
        await adapter.start();
        await monitor.refreshPoints(adapter);
        write("start",{ingress:adapter.ingressEnabled===true});
        let last=Date.now();
        while (!controller.signal.aborted && Date.now()<stop) {
            const now=Date.now();
            if (now-last>330000 || now<last) monitor.gap(now-last);
            last=now;
            write("heartbeat",{});
            await monitor.sample(adapter,()=>controller.signal.aborted || Date.now()>=stop,controller.signal);
            if (local) monitor.summary();
            const sleep=Math.min(stop,now+300000)-Date.now();
            if (sleep>0) await timers.setTimeout(sleep,null,{signal:controller.signal}).catch(e=>{
                if (e.name!=="AbortError") throw e;
            });
        }
        if (!adapter.ready) throw Error("Connection lost");
        write("stop",{early:controller.signal.aborted});
    } finally {
        monitor.summary();
        await adapter.stop();
        process.off("SIGTERM",cancel);
        process.off("SIGINT",cancel);
    }
}
module.exports={Observer,table,observe};
if (require.main===module) {
    process.umask(0o077);
    const fd=fs.openSync(process.argv[2],"wx",0o600);
    const write=(event,data)=>fs.writeSync(fd,JSON.stringify({utc:new Date().toISOString(),event,...data})+"\n");
    const config=JSON.parse(fs.readFileSync(0,"utf8"));
    const aliases=new Map(config.aliases);
    const registry=fs.openSync(process.argv[2]+".devices","wx",0o600);
    const record=(event,data)=>{
        if (event==="discovered") {
            const [ieee]=[...aliases].find(([,id])=>id===data.id);
            fs.writeSync(registry,JSON.stringify({ieee,id:data.id})+"\n");
        }
        write(event,data);
    };
    observe(config,record,aliases).catch(()=>{
        write("interrupted",{});
        process.exitCode=1;
    }).finally(()=>{fs.closeSync(registry);fs.closeSync(fd);});
}
