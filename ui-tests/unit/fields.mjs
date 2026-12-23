// node ui-tests/unit/fields.mjs  (esbuild comes with vite)
import { build } from "esbuild";
import assert from "node:assert/strict";
const { outputFiles } = await build({ entryPoints: [new URL("../../ui/src/fields.ts", import.meta.url).pathname], bundle: true, format: "esm", write: false });
const m = await import("data:text/javascript;base64," + Buffer.from(outputFiles[0].contents).toString("base64"));
const { fieldsIn, fillFields, parseTable, peopleOf, withNames } = m;

const val = (o) => (k) => o[k];
assert.equal(fillFields("Dear {{First_Name}}, order {{ order  number }}", val({ "first name": "Aya", "order number": "17" })), "Dear Aya, order 17");
assert.equal(fillFields("Hi {{first name|there}}", val({ "first name": "" })), "Hi there");
assert.equal(fillFields("Hi {{first name}}!", val({ "first name": "" })), "Hi !");
assert.equal(fillFields("Hi {{x}}", val({})), "Hi {{x}}", "unknown stays");
// formatting inside a field's name, and values that look like HTML
assert.equal(fillFields("<p>{{<b>first</b>&nbsp;name}}</p>", val({ "first name": "A<i>" }), true), "<p>A&lt;i&gt;<b></b></p>");
assert.equal(fillFields("<p>{{<b>name}}</b></p>", val({ name: "Zoé & Co" }), true), "<p>Zoé &amp; Co<b></b></p>");
assert.equal(fillFields("{{name}}", val({ name: "$& $1 {{name}}" })), "$& $1 {{name}}", "a value is not read again");
assert.deepEqual(fieldsIn("{{a}} {{b|c}}", "{{A}} {{b}} {{}}"), [{ key: "a", name: "a", or: undefined }, { key: "b", name: "b", or: undefined }]);

assert.deepEqual(parseTable('\ufeffname;email\r\n"Smith; Anna";a@x.org\r\n"say ""hi""\nthere";b@x.org\n\n'), [["name", "email"], ["Smith; Anna", "a@x.org"], ['say "hi"\nthere', "b@x.org"]]);
assert.deepEqual(parseTable("a\tb,c\n1\t2"), [["a", "b,c"], ["1", "2"]]);
const p = peopleOf(parseTable("First Name,Last Name,E-mail,Order\nAya,Benali,aya@x.org,17\nBad,One,nope,3\nAya,Benali,AYA@x.org,17\nLi,,li@x.org,"));
assert.deepEqual([p.people.length, p.bad, p.twice, p.columns], [2, [3], 1, ["First Name", "Last Name", "Order"]]);
assert.deepEqual([p.people[0].name, p.people[0].values["order"], p.people[1].name, p.people[1].values["last name"]], ["Aya Benali", "17", "Li", ""]);
assert.equal(peopleOf(parseTable("Anna,anna@x.org\nBob,bob@x.org")).people.length, 2, "no header");
assert.equal(peopleOf([["a", "b"]]).error, "No column holds email addresses.");
assert.equal(withNames({}, "Smith, Anna")["first name"], "");
assert.equal(withNames({}, "Dr. Anna Smith")["first name"], "");
assert.equal(withNames({}, "Jean Paul Martin")["last name"], "");
// 50 people: every email holds its own person's words and nobody else's
const rows = [["Name", "Email", "Amount"], ...Array.from({ length: 50 }, (_, i) => [`Person${i} Family${i}`, `p${i}@x.org`, `${i * 3} €`])];
const fifty = peopleOf(rows).people;
fifty.forEach((x, i) => assert.equal(fillFields("{{first name}} {{last name}} {{amount}} {{email}}", (k) => x.values[k]), `Person${i} Family${i} ${i * 3} € p${i}@x.org`));
console.log("fields: ok");
