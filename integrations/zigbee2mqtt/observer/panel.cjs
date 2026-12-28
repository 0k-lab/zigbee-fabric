// Optional lab viewer. No adapter, coordinator socket, MQTT publishes or access to PAN state.
"use strict";
const fs = require("node:fs");
const http = require("node:http");
const path = require("node:path");
const {Aliases} = require("./watch.cjs");

const isAP = id => /^ap_[a-f0-9]{16}$/.test(id);
const isDevice = id => /^device_[a-f0-9]{16}$/.test(id);
const ref = id => isAP(id) || isDevice(id) || id==="coordinator" ? id : null;
const changes = new Set(["join_or_rejoin","leave","child_missing","child_visible_again","route_change",
    "parent_change","gap","interrupted"]);

class Observations {
    points = [];
    devices = {};
    ingress = {};
    ap_tables = {};
    activity = [];
    stale = true;
    // Keep the current sweep separate until the corresponding snapshot arrives.
    #links = new Map();
    #missed = new Set();
    #packet = new Map();

    #note(change) {
        this.activity.push(change);
        if (this.activity.length>12) this.activity.shift();
    }

    #resetContinuity() {
        this.#missed.clear();
        this.#packet.clear();
    }

    record({event,utc,id,point,kind,matchedBy,ms,lqi,relationship,points,missing,from,to,
        observedParent,parent,routeStatus,hop}) {
        const now=Date.parse(utc);
        if (!Number.isFinite(now)) return;
        this.first_record_utc ??= utc;
        if (event==="access_points") {
            this.points=points.filter(isAP);
            for (const ap of this.#packet.keys()) if (!this.points.includes(ap)) this.#packet.delete(ap);
            for (const ap of this.#missed) if (!this.points.includes(ap)) this.#missed.delete(ap);
        } else if (event==="heartbeat") {
            const elapsed=now-Date.parse(this.last_heartbeat_utc);
            if (elapsed>330000 || elapsed<0) this.#resetContinuity();
            this.last_heartbeat_utc=utc;
            this.stale=false;
            this.#links.clear();
        } else if (["start","gap","interrupted","stop"].includes(event)) {
            this.stale=true;
            this.#resetContinuity();
        } else if (event==="table_unavailable" && isAP(point) && !this.stale && !this.#missed.has(point)) {
            this.#missed.add(point);
            this.#note({event:"ap_table_missed",utc,id:point});
        } else if (event==="table" && (isAP(point) || point==="coordinator") && Number.isFinite(ms)) {
            this.ap_tables[point]={utc,ms};
            if (this.#missed.delete(point)) this.#note({event:"ap_table_restored",utc,id:point});
        } else if (event==="neighbor_coverage") {
            this.coverage={utc,missing:missing.filter(ref)};
        }
        if (changes.has(event)) {
            this.#note({event,utc,id:ref(id),from:ref(from),to:ref(to)});
        }
        if (event==="ingress") {
            if (!isAP(point)) return;
            // A quiet AP and an Ethernet failure can look identical here.
            // Compare arrivals only within uninterrupted observation.
            const age=now-Date.parse(this.last_heartbeat_utc);
            if (!this.stale && age>=0 && age<=330000) {
                const gap=now-this.#packet.get(point);
                if (gap>330000) this.#note({event:"ap_packets_resumed",utc,id:point,seconds:Math.round(gap/1000)});
                this.#packet.set(point,now);
            } else this.#packet.delete(point);
            const rx=this.ingress[point]??={count:0};
            rx.utc=utc;
            rx.count++;
            if (!["ieee","nwk"].includes(matchedBy)) return;
        }
        if (!isDevice(id)) return;
        const row=this.devices[id]??={received:{},radio_links:{},route_changes:0};
        if (event==="ingress") {
            const counts=row.received;
            counts[point]=(counts[point]||0)+1;
            if (matchedBy==="nwk") counts.short_address=(counts.short_address||0)+1;
        } else if (event==="frame") {
            row.last_frame_utc=utc;
            if (kind==="report") row.last_report_utc=utc;
        } else if (event==="neighbor" && ref(point) && point!==id && point!=="coordinator" &&
            relationship!==4 && Number.isInteger(lqi) && lqi>=0 && lqi<=255) {
            if (!this.#links.has(id)) this.#links.set(id,{});
            this.#links.get(id)[point]={utc,lqi};
        } else if (event==="snapshot") {
            row.last_snapshot_utc=utc;
            row.radio_links=this.#links.get(id)??{};
            this.#links.delete(id);
            row.parent=ref(observedParent||parent);
            row.next_hop=routeStatus==="active" ? ref(hop) : null;
            row.route_status=row.next_hop ? "active" : null;
        } else if (event==="route_change") {
            row.route_changes++;
            row.next_hop=null;
        } else if (["leave","join_or_rejoin","address_update","address_conflict"].includes(event)) {
            this.#links.delete(id);
            row.parent=row.next_hop=null;
            row.radio_links={};
            for (const other of Object.values(this.devices)) {
                if (other.parent===id) other.parent=null;
                if (other.next_hop===id) other.next_hop=null;
                delete other.radio_links[id];
            }
            for (const links of this.#links.values()) delete links[id];
        }
    }
}

// Match watch.cjs rotation. On a rotation rebuild from the retained files so
// counts include the last writes to the old inode, without double counting.
class Journal {
    stats = new Observations();
    offset = 0;
    async update(root) {
        const file=path.join(root,"observations.jsonl");
        const current=await fs.promises.open(file,"r");
        try {
            const {ino,size}=await current.stat();
            if (this.ino!==ino || size<this.offset) {
                const next=new Observations();
                for (const suffix of [".3",".2",".1"]) {
                    try { this.parse(next,await fs.promises.readFile(file+suffix)); }
                    catch (e) { if (e.code!=="ENOENT") throw e; }
                }
                this.stats=next;
                this.ino=ino;
                this.offset=0;
            }
            if (size===this.offset) return false;
            if (size>4194304) throw Error("Invalid observer journal size");
            const buf=Buffer.alloc(size-this.offset);
            const {bytesRead}=await current.read(buf,0,buf.length,this.offset);
            this.offset+=this.parse(this.stats,buf.subarray(0,bytesRead));
            return true;
        } finally { await current.close(); }
    }
    parse(stats,buf) {
        const end=buf.lastIndexOf(10);
        if (end<0) return 0;
        for (const line of buf.toString("utf8",0,end).split("\n")) {
            try { stats.record(JSON.parse(line)); }
            catch { stats.stale=true; }
        }
        return end+1;
    }
}

class Inventory {
    members = {};
    changes = [];
    online = false;
    ready = false;
    topics = new Map();
    aliases = new Aliases();
    constructor(base,coordinator) { this.base=base; this.coordinator=coordinator; }
    change(event,name) {
        this.changes.push({event,name,utc:new Date().toISOString()});
        if (this.changes.length>20) this.changes.shift();
    }
    replace(list) {
        const members={},topics=new Map();
        if (!Array.isArray(list)) throw Error("Missing inventory");
        const owners=list.filter(d=>d.type==="Coordinator");
        if (owners.length!==1 || owners[0].ieee_address!==this.coordinator) throw Error("Wrong coordinator");
        for (const device of list) {
            if (device.type==="Coordinator") continue;
            const {friendly_name:name,ieee_address:ieee}=device;
            if (!/^0x[0-9a-f]{16}$/i.test(ieee) || typeof name!=="string" ||
                !name || name.length>200 || /[+#\0]/.test(name)) throw Error("Invalid device");
            const id=this.aliases.get(ieee.toLowerCase());
            const topic=this.base+"/"+name+"/availability";
            if (members[id] || topics.has(topic)) throw Error("Ambiguous inventory");
            topics.set(topic,id);
            const old=this.members[id];
            const same=this.topics.get(topic)===id;
            members[id]={
                name:name.replace(/0x[0-9a-f]{16}/ig,id),
                type:device.type==="Router"?"router":device.type==="EndDevice"?"end":"unknown",
                model:String(device.definition?.model??device.model_id??"").slice(0,160),
                status:same?old.status:"unknown",since:same?old.since:undefined,
            };
        }
        if (this.ready) {
            for (const [id,d] of Object.entries(this.members)) if (!members[id]) this.change("removed",d.name);
            for (const [id,d] of Object.entries(members)) {
                if (!this.members[id]) this.change("added",d.name);
                else if (this.members[id].name!==d.name) this.change("renamed",d.name);
            }
        }
        this.topics=topics;
        this.members=members;
        this.ready=true;
        this.updated=Date.now()/1000;
    }
    availability(topic,state) {
        const d=this.members[this.topics.get(topic)];
        if (!d) return;
        if (state!=="online" && state!=="offline") {
            d.status="unknown";
            delete d.since;
        } else if (d.status!==state) {
            if (d.status!=="unknown") {
                this.change(state,d.name);
                d.since=this.changes.at(-1).utc;
            }
            d.status=state;
        }
    }
}

function subscribe({server,base_topic:base,user,password},inventory,changed) {
    if (!/^mqtts?:\/\//.test(server) || !/^[\p{L}\p{N}_-]+(?:\/[\p{L}\p{N}_-]+)*$/u.test(base)) throw Error("Invalid panel MQTT settings");
    const client=require("mqtt").connect(server,{username:user,password,clean:true,resubscribe:false,
        reconnectPeriod:5000,connectTimeout:5000});
    const devices=base+"/bridge/devices",state=base+"/bridge/state";
    function listen(topics) {
        if (topics.length) client.subscribe(topics,(err,grants)=>{
            if (err || !grants || grants.length!==topics.length || grants.some(g=>g.qos>2)) {
                inventory.ready=false;
                changed();
            }
        });
    }
    client.on("connect",()=>listen([devices,state]));
    client.on("error",()=>console.error("Panel MQTT connection failed"));
    client.on("close",()=>{
        inventory.online=inventory.ready=false;
        inventory.topics.clear();
        changed();
    });
    client.on("message",(topic,payload)=>{
        try {
            if (payload.length>4194304) throw Error("Oversize message");
            const value=JSON.parse(payload);
            if (topic===state) inventory.online=value.state==="online";
            else if (topic===devices) {
                const old=inventory.topics;
                inventory.replace(value);
                const removed=[...old.keys()].filter(t=>!inventory.topics.has(t));
                if (removed.length) client.unsubscribe(removed);
                listen([...inventory.topics.keys()].filter(t=>old.get(t)!==inventory.topics.get(t)));
            } else inventory.availability(topic,value.state);
        } catch {
            if (topic===state) inventory.online=false;
            else if (topic===devices) inventory.ready=false;
            else inventory.availability(topic,undefined); // Cleared retained message or invalid payload.
        }
        changed();
    });
    return client;
}

function panel(root,config) {
    const html=fs.readFileSync(path.join(__dirname,"panel.html"));
    const labels=Object.fromEntries(Object.entries(config.ap_names??{}).filter(([id,label])=>
        isAP(id) && typeof label==="string" && label.length>0 && label.length<=64));
    const journal=new Journal(),inventory=new Inventory(config.base_topic,config.coordinator);
    const viewers=new Set();
    let dirty=true,reading=false,healthy=false;
    const mqtt=subscribe(config,inventory,()=>{dirty=true;});
    // Fan out a single invalidation per second. Slow readers recover via /stats.
    async function tick() {
        if (reading) return;
        reading=true;
        try {
            const updated=await journal.update(root);
            dirty ||= updated || !healthy;
            healthy=true;
        } catch {
            dirty ||= healthy;
            healthy=false;
            journal.ino=null;
        } finally { reading=false; }
        if (!dirty) return;
        dirty=false;
        for (const res of viewers) if (!res.write("event: sync\ndata: 1\n\n")) res.destroy();
    }
    const server=http.createServer((req,res)=>{
        const origin="http://"+req.headers.host;
        res.setHeader("Cache-Control","no-store");
        res.setHeader("X-Content-Type-Options","nosniff");
        res.setHeader("Content-Security-Policy","default-src 'none'; connect-src 'self'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'");
        if (!/^(localhost|127\.0\.0\.1)(:\d+)?$/.test(req.headers.host) ||
            (req.headers.origin && req.headers.origin!==origin) ||
            ["cross-site","same-site"].includes(req.headers["sec-fetch-site"])) return res.writeHead(403).end();
        if (req.method!=="GET") return res.writeHead(405).end();
        if (req.url==="/") return res.writeHead(200,{"Content-Type":"text/html; charset=utf-8"}).end(html);
        if (req.url==="/stats") {
            const {online,ready,members,changes}=inventory;
            const stats=journal.stats;
            const generated=Date.now()/1000;
            return res.writeHead(200,{"Content-Type":"application/json"}).end(JSON.stringify({stats:{
                ...stats,labels,generated,stale:!healthy || stats.stale,inventory_ok:online&&ready,
                inventory_at:inventory.updated,members,changes,
            }}));
        }
        if (req.url!=="/events") return res.writeHead(404).end();
        if (viewers.size>=12) return res.writeHead(503).end();
        res.writeHead(200,{"Content-Type":"text/event-stream","X-Accel-Buffering":"no"});
        viewers.add(res);
        res.on("close",()=>viewers.delete(res));
        res.write("event: sync\ndata: 1\n\n");
    });
    server.once("listening",()=>{
        const timer=setInterval(tick,1000);
        const ping=setInterval(()=>{for (const res of viewers) res.write(": ping\n\n");},15000);
        void tick();
        server.once("close",()=>{clearInterval(timer);clearInterval(ping);mqtt.end(true);});
    });
    return server;
}

if (require.main===module) {
    const config=JSON.parse(fs.readFileSync(process.argv[2],"utf8"));
    config.coordinator=JSON.parse(fs.readFileSync("observer.json","utf8")).coordinator;
    panel(process.cwd(),config).listen(8787,"127.0.0.1");
}
module.exports={panel,Journal,Inventory};
