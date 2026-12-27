"use strict";

// These functions are embedded in the pinned modules by stage.cjs.
// Resolve short addresses while the scan still has its original inventory.
function fabricSnapshot(topology, started, names, routingTables, includeRoutes) {
    const ids=new Map(topology.nodes.map(n=>[n.networkAddress,n.ieeeAddr]));
    if (ids.size!==topology.nodes.length) throw Error("Ambiguous network map addresses");
    const fabric={started,aps:names};
    if (includeRoutes) {
        fabric.routes=[];
        for (const [device,rows] of routingTables) {
            for (const row of rows) {
                if (row.status!=="ACTIVE") continue;
                const from=device.ieeeAddr, to=ids.get(row.nextHopAddress), destination=ids.get(row.destinationAddress);
                if (to && destination && from!==to && from!==destination)
                    fabric.routes.push({from,to,destination});
            }
        }
    }
    topology.fabric=fabric;
    return ids;
}

// Keep the original neighbor selection and layout for ordinary maps.
// Never rank Ethernet by synthetic LQI, or treat a missing table as offline.
function fabricView(map, availability, filters, expired) {
    const {aps,routes}=map.fabric;
    const coordinator=map.nodes.find(n=>n.type==="Coordinator").ieeeAddr;
    const isAP=id=>Object.hasOwn(aps,id);
    const infrastructure=id=>id===coordinator || isAP(id);
    const endDevices=new Set(map.nodes.filter(n=>n.type==="EndDevice").map(n=>n.ieeeAddr));
    const offline=new Set(map.nodes.filter(n=>!infrastructure(n.ieeeAddr) &&
        availability?.[n.friendlyName]?.state==="offline").map(n=>n.ieeeAddr));
    const visible=(a,b)=>!filters.fresh || (!expired && !offline.has(a) && !offline.has(b));
    const nodes=map.nodes.map(n=>{
        const id=n.ieeeAddr;
        if (isAP(id)) return {...n,friendlyName:aps[id]};
        return n;
    });
    const links=filters.routes ? [] : map.links.filter(l=>{
        const a=l.source.ieeeAddr,b=l.target.ieeeAddr;
        if (a===coordinator || b===coordinator) return false;
        // The target owns the table. AP tables may supply a backbone 255
        // for a router. Keep only the reading at the router, as on its card.
        // A direct end-device child has only the AP's parent observation.
        if (isAP(b) && !(endDevices.has(a) && l.relationship===1)) return false;
        return visible(a,b) && (!filters.min || l.lqi>=filters.min);
    });
    const hops=new Map();
    if (filters.routes && routes) for (const {from,to,destination} of routes) {
        if (filters.destination && destination!==filters.destination) continue;
        if (!visible(from,to) || (filters.fresh && offline.has(destination))) continue;
        const id=from+"-"+to;
        if (!hops.has(id)) hops.set(id,{id,source:from,target:to,count:0});
        hops.get(id).count++;
    }
    const ethernet=Object.keys(aps).map(id=>({source:coordinator,target:id,id:"ethernet-"+id,
        label:"Ethernet",labelVisible:true,fill:"#06b6d4",size:2}));
    function graph(vertices,edges) {
        const styled=vertices.map(v=>{
            if (isAP(v.id)) return {...v,fill:"#06b6d4",icon:undefined};
            if (offline.has(v.id)) return {...v,fill:"#8793a3",icon:undefined,label:v.label+" · offline"};
            return v;
        });
        if (!filters.routes) {
            const radio=filters.fresh ? edges : edges.map(edge=>
                expired || offline.has(edge.source) || offline.has(edge.target)
                    ? {...edge,fill:"#8793a3",label:"stale · "+edge.label} : edge);
            return [styled,[...ethernet,...radio]];
        }
        const active=Array.from(hops.values(),h=>({...h,fill:"#f59e0b",size:2,
            label:filters.destination?"":String(h.count),labelVisible:!filters.destination}));
        // Standalone Ethernet inventory lines would imply unobserved hops here.
        return [styled,active];
    }
    return {nodes,links,graph,isAP,offline:offline.size,hops:hops.size};
}

function fabricToolbar(react,map,view,filters,update,expired) {
    const {jsx,jsxs}=react;
    const set=(key,value)=>update(old=>({...old,[key]:value}));
    const toggle=(key,label)=>jsxs("label",{className:"inline-flex items-center gap-2",children:[
        jsx("input",{type:"checkbox",className:"checkbox checkbox-sm",checked:filters[key],
            onChange:e=>set(key,e.target.checked)}),label]});
    const routes=map.fabric.routes;
    const unsupported=filters.routes && map.fabric.unsupported?.length;
    const failures=map.nodes.filter(n=>n.failed?.includes(filters.routes?"routingTable":"lqi")).length;
    const choice=(value,label)=>jsx("option",{value,children:label},value);
    const destinations=map.nodes.map(n=>choice(n.ieeeAddr,map.fabric.aps[n.ieeeAddr]??n.friendlyName));
    const key=(color,text)=>jsxs("span",{className:"inline-flex items-center gap-1",children:[
        jsx("span",{"aria-hidden":true,style:{background:color,width:10,height:10,borderRadius:"50%"}}),text
    ]},text);
    const status=filters.routes
        ? key("#f59e0b",view.hops+" next hops · "+(filters.destination?"toward selected device":"counts by destination")+" · snapshot")
        : [key("#06b6d4","AP → Router LQI"),key("#8793a3","Offline ("+view.offline+")")];
    return jsxs("div",{className:"flex flex-wrap items-center gap-3 p-2 text-sm bg-base-200 rounded-lg",children:[
        jsx("strong",{children:"Fabric"}),
        jsxs("select",{className:"select select-sm w-auto","aria-label":"Fabric map view",title:routes?"Select map view":"Enable routes above and reload the map",
            value:filters.routes?"routes":"neighbors",onChange:e=>set("routes",e.target.value==="routes"),
            children:[choice("neighbors","Neighbors"),jsx("option",{value:"routes",disabled:!routes,
                children:routes?"Active routes":"Routes · enable routes and reload"})]}),
        filters.routes ? jsx("select",{"aria-label":"Route destination",className:"select select-sm w-auto",
            value:filters.destination,onChange:e=>set("destination",e.target.value),
            children:[choice("","All destinations"),...destinations]})
            : jsxs("label",{className:"inline-flex items-center gap-2",children:["Min LQI",
                jsx("input",{type:"range",min:0,max:255,step:1,"aria-label":"Min LQI",value:filters.min,
                    onChange:e=>set("min",Number(e.target.value))}),String(filters.min)]}),
        toggle("fresh","Hide stale & offline links"),
        jsx("span",{className:"inline-flex items-center gap-3",children:status}),
        jsx("span",{className:expired?"font-semibold text-warning":"",children:
            "Scan "+new Date(map.fabric.started).toLocaleTimeString()+
            (unsupported?" · "+unsupported+" unsupported":"")+
            (failures?" · "+failures+" missing tables":"")+(expired?" · stale, reload map":"")})
    ]});
}

module.exports={fabricSnapshot,fabricView,fabricToolbar};
