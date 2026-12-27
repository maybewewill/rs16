// The scripts of the docs in a small stand-in for a browser: `node docs_js.mjs OUT`.
// It prints the plugins of the designer as JSON, for the test that reads them as Python.
import assert from "node:assert/strict";
import fs from "node:fs";
import vm from "node:vm";

const out = process.argv[2];
const read = (name) => fs.readFileSync(`${out}/docs/${name}`, "utf8");

class Element {
  constructor(tag, attributes = {}, text = "") {
    this.tagName = tag.toUpperCase();
    this.attributes = attributes;
    this.own = text;
    this.children = [];
    this.listeners = {};
    this.hidden = false;
    this.value = "";
    this.clicks = 0;
  }
  get textContent() { return this.own + this.children.map((c) => c.textContent).join(""); }
  set textContent(text) { this.own = text; this.children = []; }
  get cells() { return this.children; }
  getAttribute(name) { return this.attributes[name] ?? null; }
  setAttribute(name, value) { this.attributes[name] = String(value); }
  removeAttribute(name) { delete this.attributes[name]; }
  appendChild(child) { this.children.push(child); return child; }
  addEventListener(name, run) { (this.listeners[name] ||= []).push(run); }
  tell(name, event = {}) { (this.listeners[name] || []).forEach((run) => run({ target: this, preventDefault() {}, ...event })); }
  click() { this.clicks += 1; this.tell("click"); }
  querySelector(what) { return this.children.find((c) => c.tagName === what.toUpperCase()) || null; }
  scrollIntoView() {}
  select() {}
  showModal() { this.open = true; }
  close() { this.open = false; }
}

/** Runs docs.js on a page that has `elements` for its selectors. */
function open(store, elements) {
  const root = new Element("html", store["rs16-theme"] === "light" ? { "data-theme": "light" } : {});
  const page = new Element("document");
  const ids = {};
  for (const e of Object.values(elements).flat()) if (e.attributes.id) ids[e.attributes.id] = e;
  const document = {
    documentElement: root,
    currentScript: { src: "https://example.test/rs16/docs/docs.js" },
    querySelectorAll: (what) => elements[what] || [],
    querySelector: (what) => (elements[what] || [])[0] || null,
    getElementById: (id) => ids[id] || null,
    createElement: (tag) => new Element(tag),
    addEventListener: (name, run) => page.addEventListener(name, run),
  };
  const context = {
    document, URL, console, setTimeout: () => 0,
    localStorage: { getItem: (k) => store[k] ?? null, setItem: (k, v) => { store[k] = String(v); } },
    // The computer wants light: only what the visitor chose counts.
    matchMedia: () => ({ matches: true }),
    fetch: async (url) => ({ ok: true, json: async () => JSON.parse(read(new URL(url).pathname.split("/").pop())) }),
  };
  context.window = context;
  vm.runInNewContext(read("docs.js"), context);
  return { root, page, search: context.docsSearch };
}

// Dark, unless the visitor chose light; the choice stays.
{
  const store = {};
  const button = () => new Element("button", { "data-theme-switch": "" });
  let b = button();
  let { root } = open(store, { "[data-theme-switch]": [b] });
  assert.equal(root.getAttribute("data-theme"), null);
  assert.equal(b.textContent, "Light");
  b.click();
  assert.equal(root.getAttribute("data-theme"), "light");
  assert.equal(store["rs16-theme"], "light");
  b = button();
  ({ root } = open(store, { "[data-theme-switch]": [b] }));
  assert.equal(root.getAttribute("data-theme"), "light");
  assert.equal(b.textContent, "Dark");
  b.click();
  assert.equal(root.getAttribute("data-theme"), null);
  assert.equal(store["rs16-theme"], "dark");
}

// The language of the signatures, which stays for the next page.
{
  const store = {};
  const parts = () => {
    const langs = ["py", "rust", "cpp"].map((lang) => new Element("button", { "data-lang": lang }));
    const signatures = ["py", "rust", "cpp"].map((lang) => new Element("pre", { "data-lang": lang }));
    return { langs, signatures, elements: { ".langs button[data-lang]": langs, ".fn > .sig[data-lang], .fn > .note[data-lang]": signatures } };
  };
  let page = parts();
  open(store, page.elements);
  assert.deepEqual(page.signatures.map((s) => s.hidden), [false, true, true]);
  page.langs[1].click();
  assert.deepEqual(page.signatures.map((s) => s.hidden), [true, false, true]);
  assert.deepEqual(page.langs.map((s) => s.getAttribute("aria-pressed")), ["false", "true", "false"]);
  page = parts();
  open(store, page.elements);
  assert.deepEqual(page.signatures.map((s) => s.hidden), [true, false, true]);
}

// The field over a table, and the one for the source of a Pawn plugin.
{
  const rows = ["set_user_health", "get_user_health", "give_item"].map((name) => {
    const row = new Element("tr");
    row.appendChild(new Element("td", {}, name));
    row.appendChild(new Element("td", {}, " in fun"));
    return row;
  });
  const field = new Element("input", { "data-table": "names" });
  const source = new Element("textarea", { "data-names": "names" });
  const count = new Element("small", { id: "names-count" });
  open({}, { "input.filter[data-table]": [field], "textarea[data-names]": [source], "#names tbody tr": rows, count: [count] });
  field.value = "FUN  health";
  field.tell("input");
  assert.deepEqual(rows.map((r) => r.hidden), [false, false, true]);
  assert.equal(count.textContent, "2 of 3");
  field.value = "";
  field.tell("input");
  assert.equal(count.textContent, "3 of 3");
  source.value = '// give_item\nset_user_health(id, 50); client_print(0, print_chat, "get_user_health");';
  source.tell("input");
  assert.deepEqual(rows.map((r) => r.hidden), [false, true, true]);
}

// Search: the best match first, for every name in the list.
{
  const dialog = new Element("dialog");
  const input = dialog.appendChild(new Element("input"));
  const list = dialog.appendChild(new Element("ul"));
  const opener = new Element("button", { "data-find": "" });
  const { page, search } = open({}, { "dialog.find": [dialog], "[data-find]": [opener] });
  const index = JSON.parse(read("search.json"));

  const bare = (name) => name.replace(/\(.*$/, "").trim().toLowerCase();
  for (const query of new Set(index.map(([name]) => bare(name)).filter(Boolean))) {
    const first = search(query, index)[0];
    assert.ok(first, `nothing for ${query}`);
    assert.equal(bare(first[0]), query, `${query} finds ${first[0]} first`);
  }
  const place = (query) => search(query, index)[0][2];
  assert.match(place("set_user_health"), /^api\/player-state\.html#player-(set_)?health$/);
  assert.match(place("health"), /health/);
  assert.equal(search("zone add_round", index)[0][0], "Zone.add_round");
  assert.equal(place("cs_get_user_money"), place("player.money"));
  assert.equal(search("qwxz", index).length, 0);
  // What somebody wants, in their own words: the function is among the first five.
  for (const [query, name] of [
    ["give money", "player.add_money"], ["give a weapon", "player.give_item"], ["how do i kick a player", "player.kick"],
    ["teleport player", "player.set_origin"], ["change map", "mod.change_level"], ["show text on the screen", "mod.hud"],
    ["set health", "player.set_health"], ["play sound", "player.emit_sound"], ["save data", "Saved data, time and cvars"],
    ["run every second", "Scheduler.every"], ["glow", "RenderFx.GLOW_SHELL"], ["god mode", "player.set_godmode"],
    ["strip weapons", "player.strip_weapons"], ["open a menu", "player.open_menu"], ["freeze player", "player.set_maxspeed"],
  ]) {
    const first = search(query, index).slice(0, 5).map((e) => e[0]);
    assert.ok(first.includes(name), `${query} finds ${first}, not ${name}`);
  }

  // `/` opens it, but not while somebody writes.
  const key = (name, target = new Element("body")) => page.tell("keydown", { key: name, target });
  key("/", new Element("textarea"));
  assert.ok(!dialog.open);
  key("/");
  assert.ok(dialog.open);
  await new Promise((done) => setImmediate(done));
  input.value = "health";
  input.tell("input");
  const rows = list.children;
  const chosen = () => rows.findIndex((r) => r.getAttribute("aria-selected") === "true");
  assert.ok(rows.length > 1);
  assert.equal(chosen(), 0);
  key("ArrowDown", input);
  assert.equal(chosen(), 1);
  key("ArrowUp", input);
  key("ArrowUp", input);
  assert.equal(chosen(), rows.length - 1);
  key("ArrowDown", input);
  key("Enter", input);
  const link = rows[0].querySelector("a");
  assert.equal(link.clicks, 1);
  assert.equal(link.href, `https://example.test/rs16/docs/${place("health")}`);
  assert.ok(!dialog.open);
  opener.click();
  assert.ok(dialog.open);
}

// The designer: a plugin for every kind of thing it makes.
{
  const context = {};
  vm.runInNewContext(read("designer.js"), context);
  const { menu, menuPage, hud, effect } = context.designer;
  const set = { title: 'Guns "all"', items: "# Rifles\nAK-47 | weapon_ak47\nM4A1 | weapon_m4a1\n---\nNothing\\", per: 7, time: -1, exit: true };
  const plugins = [menu(set), menu({ ...set, per: 2, time: 10, exit: false })];
  const plain = (page) => Array.from(page.rows, (r) => r[0].replace(/\\[ywrd]/g, ""));
  assert.deepEqual(plain(menuPage(set, 0)), ['Guns "all"', "", "Rifles", "1. AK-47", "2. M4A1", "", "3. Nothing\\", "", "0. Exit"]);
  const second = menuPage({ ...set, per: 2 }, 5);
  assert.equal(second.page, 1);
  assert.deepEqual(plain(second), ['Guns "all" 2/2', "", "1. Nothing\\", "", "8. Back", "9. More", "0. Exit"]);
  const words = { text: 'Round "1"\nGo', x: -1, y: 0.24, color: "#ffd200", effect: "0", hold: 2.5, channel: 1 };
  for (const kind of ["hud", "dhud"]) plugins.push(hud({ ...words, kind }));
  const look = { color: "#00c8ff", alpha: 200, size: 150, width: 12, life: 6, noise: 10 };
  for (const kind of ["ring", "beam", "light", "implosion", "fade", "shake"]) plugins.push(effect({ ...look, kind }));
  console.log(JSON.stringify(plugins));
}
