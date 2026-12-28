// The upstream release job downloads translations before Vite runs.
// Restore editable JSON from the locked npm build without running its JS.
"use strict";
const fs = require("node:fs");
const assert = require("node:assert/strict");
const {createHash} = require("node:crypto");
const {parse} = require("../build/zigbee2mqtt/node_modules/acorn");

const js = fs.readFileSync("build/zigbee2mqtt/node_modules/zigbee2mqtt-frontend/dist/assets/index-d7144f09.js");
assert.equal(createHash("sha256").update(js).digest("hex"),
    "8db431bee1f0558d322663957e544558ad4bedfeb5b77e14917ec041879ae073");
const globals = new Map();
for (const statement of parse(js.toString(), {ecmaVersion: "latest", sourceType: "module"}).body) {
    for (const decl of statement.declarations ?? []) globals.set(decl.id.name, decl.init);
}

function read(node) {
    switch (node.type) {
        case "Identifier": return read(globals.get(node.name));
        case "Literal": return node.value;
        case "TemplateLiteral":
            assert.equal(node.expressions.length, 0);
            return node.quasis[0].value.cooked;
        case "ArrayExpression": return node.elements.map(read);
        case "ObjectExpression":
            return Object.fromEntries(node.properties.map(p => [p.key.name ?? p.key.value, read(p.value)]));
        default: throw Error("Unexpected translation expression " + node.type);
    }
}

const dir = process.argv[2] + "/src/i18n/locales";
const resources = read(globals.get("WN")); // resources passed to i18next in this pinned bundle
assert.deepEqual(resources.en, JSON.parse(fs.readFileSync(dir + "/en.json")));
const files = Object.entries(resources).map(([key, data]) => [
    (key === "zh-CN" ? "chs" : key) + ".json", JSON.stringify(data, null, 2) + "\n",
]).sort();
assert.deepEqual(files.map(([name]) => name), fs.readdirSync(dir).filter(n => n !== "localeNames.json").sort());
const hash = createHash("sha256");
for (const [, json] of files) hash.update(json);
assert.equal(hash.digest("hex"), "adea7fedc70360fbeae783b6ce995946db333bc23a3bcf08190b0bb7de72cfae");
for (const [name, json] of files) fs.writeFileSync(dir + "/" + name, json);
console.log("Verified 23 frontend locale files");
