// Optional browser checks. Run after tools/test-client.sh with playwright-core on NODE_PATH.
"use strict";
const {chromium,webkit}=require("playwright-core");
const {panel}=require("../build/zigbee2mqtt/panel.cjs");
const {Aedes}=require("node:module").createRequire(require.resolve("../build/zigbee2mqtt/panel.cjs"))("aedes");
const {Aliases}=require("../build/zigbee2mqtt/watch.cjs");
const {once}=require("node:events");
const assert=require("node:assert/strict");
const net=require("node:net"),os=require("node:os"),fs=require("node:fs"),path=require("node:path");
const {test}=require("node:test");

for (const engine of [chromium,webkit]) test(engine.name()+" Fabric overview",async t=>{
    const root=fs.mkdtempSync(path.join(os.tmpdir(),"fabric-view-"));
    const broker=await Aedes.createBroker();
    const tcp=net.createServer(broker.handle).listen(0,"127.0.0.1");
    await once(tcp,"listening");
    const coordinator="0x0200000000000001";
    const points=["ap_abc000000000001a","ap_abc000000000002b"];
    const view=panel(root,{coordinator,base_topic:"lab",server:"mqtt://127.0.0.1:"+tcp.address().port,
        ap_names:{[points[0]]:"Studio",[points[1]]:"Hall"}});
    view.listen(0,"127.0.0.1");
    await once(view,"listening");
    t.after(()=>{
        view.close();view.closeAllConnections();broker.close();tcp.close();
        fs.rmSync(root,{recursive:true,force:true});
    });
    const publish=(topic,value)=>new Promise(resolve=>broker.publish({
        topic:"lab/"+topic,payload:Buffer.from(JSON.stringify(value)),qos:0,retain:true},resolve));
    const owner={type:"Coordinator",ieee_address:coordinator};
    const devices=["Studio / Desk","Hall / Sensor","Kitchen / Lamp"].map((friendly_name,i)=>({
        friendly_name,type:i===1?"EndDevice":"Router",ieee_address:"0x020000000000000"+(i+2),
        model_id:i===1?"TH-01":"Lamp"
    }));
    const write=(event,data={},sec=0)=>fs.appendFileSync(path.join(root,"observations.jsonl"),
        JSON.stringify({event,...data,utc:new Date(Date.now()-sec*1000).toISOString()})+"\n");
    write("heartbeat");
    write("access_points",{points});
    write("table",{point:"coordinator",ms:1});
    for (const point of points) write("table",{point,ms:73});
    for (const [i,device] of devices.entries()) {
        const id=new Aliases().get(device.ieee_address);
        const point=points[i%2];
        write("frame",{id,kind:"report"});
        write("neighbor",{id,point,lqi:190});
        write("snapshot",{id,parent:point,routeStatus:"active",hop:point});
        for(let j=0;j<4+i;j++)write("ingress",{id,point,matchedBy:"ieee"});
        await publish(device.friendly_name+"/availability",{state:"online"});
    }
    await publish("bridge/devices",[owner,...devices]);
    await publish("bridge/state",{state:"online"});
    const browser=await engine.launch();
    t.after(()=>browser.close());
    const errors=[];
    const pages=await Promise.all(["uk-UA","en-US"].map(async (locale,i)=>{
        const page=await browser.newPage({locale,viewport:{width:i?1280:375,height:860}});
        page.setDefaultTimeout(7000);
        page.on("pageerror",e=>errors.push(e.message));
        await page.goto("http://127.0.0.1:"+view.address().port+"/");
        await page.getByText(i?"Network running":"Мережа працює",{exact:true}).waitFor();
        assert.equal(await page.locator(".device").count(),3);
        assert.equal(await page.locator("#stations h3").count(),2);
        assert.equal(await page.locator("#stations h3").first().textContent(),"Studio");
        await page.locator("#q").fill("Studio");
        await page.locator(".device").click();
        await page.locator("#lang").selectOption(i?"uk":"en");
        assert.equal(await page.locator(".device").count(),1);
        assert.match(await page.locator(".detail").textContent(),/190/);
        assert(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth));
        await page.reload();
        await page.getByText(i?"Мережа працює":"Network running",{exact:true}).waitFor();
        return page;
    }));
    const [page,mobile]=pages;
    await publish(devices[1].friendly_name+"/availability",{state:"offline"});
    await page.getByText("Devices offline",{exact:true}).waitFor();
    await mobile.getByText("Є пристрої офлайн",{exact:true}).waitFor();
    for (const p of pages) {
        await p.locator("#notice .jump").click();
        await p.locator(".reason").filter({hasText:p===page?"battery":"батарею"}).waitFor();
        assert(await p.evaluate(()=>document.documentElement.scrollWidth<=innerWidth));
    }
    write("table_unavailable",{point:points[0]});
    await page.getByText("Neighbor survey missed",{exact:true}).waitFor();
    write("table",{point:points[0],ms:19});
    await mobile.getByText("Таблиця сусідів знову доступна",{exact:true}).waitFor();
    await page.locator("#stations").getByText("Receiving",{exact:true}).first().waitFor();
    if (process.env.PANEL_SCREENSHOTS && engine===chromium) {
        for (const p of pages) await p.screenshot({path:path.join(process.env.PANEL_SCREENSHOTS,p.viewportSize().width+".png"),fullPage:true});
    }
    write("access_points",{points:[...points,"ap_abc000000000003c"]});
    await page.getByText("Check AP · 00003c",{exact:true}).waitFor();
    write("table",{point:"ap_abc000000000003c",ms:17});
    await page.locator("#headline").getByText("Check Ethernet",{exact:true}).waitFor();
    await page.getByText("Table only",{exact:true}).waitFor();
    write("ingress",{point:"ap_abc000000000003c"});
    await page.getByText("Devices offline",{exact:true}).waitFor();
    write("interrupted");
    await page.getByText("Observer data is stale",{exact:true}).waitFor();
    await publish("bridge/devices",[owner]);
    await page.getByText("Devices · 0",{exact:true}).waitFor();
    assert.deepEqual(errors,[]);
});
