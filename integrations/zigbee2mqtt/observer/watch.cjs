// Supervised local observer. The service account owns only its private journal directory.
"use strict";
const fs = require("node:fs");
const {createHash} = require("node:crypto");
const {observe} = require("./observe.cjs");

class Aliases extends Map {
    get(ieee) {
        return "device_"+createHash("sha256").update(ieee).digest("hex").slice(0,16);
    }
}

function journal(limit=4*1024*1024) {
    const file="observations.jsonl";
    return (event,data)=>{
        const line=JSON.stringify({utc:new Date().toISOString(),event,...data})+"\n";
        const size=Buffer.byteLength(line);
        if (size>limit) throw Error("Oversize observation");
        if ((fs.statSync(file,{throwIfNoEntry:false})?.size??0)+size>limit) {
            for (let i=3;i>0;i--) {
                const old=i===1?file:file+"."+(i-1);
                if (fs.existsSync(old)) fs.renameSync(old,file+"."+i);
            }
        }
        fs.appendFileSync(file,line,{mode:0o600});
    };
}

if (require.main===module) {
    process.umask(0o077);
    delete process.env.ZIGGURAT_LIGHTING;
    delete process.env.ZIGGURAT_PILOT;
    const write=journal();
    const {network,coordinator}=JSON.parse(fs.readFileSync("observer.json","utf8"));
    if (coordinator!==process.env.ZIGGURAT_EXPECTED_IEEE) throw Error("Observer identity mismatch");
    observe({network,coordinator,seconds:86400},write,new Aliases(),true).catch(()=>{
        write("interrupted",{});
        process.exitCode=1;
    });
}
module.exports={journal,Aliases};
