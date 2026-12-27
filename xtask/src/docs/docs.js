/* The docs: language of the signatures, light and dark, search, filters, copy buttons. */
(function () {
  "use strict";
  var here = document.currentScript ? document.currentScript.src : "docs.js";
  var all = function (what, from) { return Array.prototype.slice.call((from || document).querySelectorAll(what)); };
  var keep = {
    get: function (key) { try { return localStorage.getItem(key); } catch (e) { return null; } },
    set: function (key, value) { try { localStorage.setItem(key, value); } catch (e) { /* private window */ } }
  };

  /* Light and dark. */
  var root = document.documentElement;
  var themes = all("[data-theme-switch]");
  function theme(light) {
    if (light) root.setAttribute("data-theme", "light"); else root.removeAttribute("data-theme");
    themes.forEach(function (b) { b.textContent = light ? "Dark" : "Light"; });
  }
  theme(keep.get("rs16-theme") === "light");
  themes.forEach(function (b) {
    b.addEventListener("click", function () {
      var light = root.getAttribute("data-theme") !== "light";
      keep.set("rs16-theme", light ? "light" : "dark");
      theme(light);
    });
  });

  /* The language of the signatures. */
  var langs = all(".langs button[data-lang]");
  function language(lang) {
    if (!langs.some(function (b) { return b.getAttribute("data-lang") === lang; })) lang = "py";
    langs.forEach(function (b) { b.setAttribute("aria-pressed", String(b.getAttribute("data-lang") === lang)); });
    all(".fn > .sig[data-lang], .fn > .note[data-lang]").forEach(function (e) { e.hidden = e.getAttribute("data-lang") !== lang; });
  }
  if (langs.length) {
    language(keep.get("rs16-lang") || "py");
    langs.forEach(function (b) {
      b.addEventListener("click", function () {
        var lang = b.getAttribute("data-lang");
        keep.set("rs16-lang", lang);
        language(lang);
      });
    });
  }

  /* A field that filters the rows of the table below it. */
  all("input.filter[data-table]").forEach(function (field) {
    var rows = all("#" + field.getAttribute("data-table") + " tbody tr");
    var count = document.getElementById(field.getAttribute("data-table") + "-count");
    function filter() {
      var words = field.value.toLowerCase().split(/\s+/).filter(Boolean);
      var shown = 0;
      rows.forEach(function (row) {
        var text = row.textContent.toLowerCase();
        var on = words.every(function (w) { return text.indexOf(w) >= 0; });
        row.hidden = !on;
        if (on) shown += 1;
      });
      if (count) count.textContent = shown + " of " + rows.length;
    }
    field.addEventListener("input", filter);
    if (field.value) filter();
  });

  /* A field for the source of a Pawn plugin: the table shows the names that are in it. */
  all("textarea[data-names]").forEach(function (field) {
    var table = field.getAttribute("data-names");
    var rows = all("#" + table + " tbody tr"), count = document.getElementById(table + "-count");
    field.addEventListener("input", function () {
      var used = {}, shown = 0;
      var source = field.value.replace(/\/\*[\s\S]*?\*\//g, " ").replace(/\/\/.*/g, " ").replace(/"(?:[^"\n^]|\^.)*"/g, " ");
      (source.match(/[A-Za-z_]\w*/g) || []).forEach(function (word) { used["$" + word] = true; });
      rows.forEach(function (row) {
        row.hidden = Boolean(field.value.trim()) && !used["$" + row.cells[0].textContent];
        if (!row.hidden) shown += 1;
      });
      if (count) count.textContent = shown + " of " + rows.length;
    });
  });

  /* Buttons that copy a text, and texts that come from a file. */
  all("[data-from]").forEach(function (box) {
    fetch(box.getAttribute("data-from")).then(function (r) {
      if (!r.ok) throw new Error(r.status);
      return r.text();
    }).then(function (text) { box.textContent = text; }).catch(function () {
      box.textContent = "This text could not be loaded. Open " + box.getAttribute("data-from") + " instead.";
    });
  });
  all("[data-copy]").forEach(function (b) {
    var name = b.textContent;
    b.addEventListener("click", function () {
      var from = document.getElementById(b.getAttribute("data-copy"));
      var told = function (text) { b.textContent = text; setTimeout(function () { b.textContent = name; }, 2000); };
      if (!navigator.clipboard) { getSelection().selectAllChildren(from); told("Selected: press Ctrl+C"); return; }
      navigator.clipboard.writeText(from.textContent).then(function () { told("Copied"); }, function () {
        getSelection().selectAllChildren(from);
        told("Selected: press Ctrl+C");
      });
    });
  });

  /* The part of the page that is on the screen, in the list of its heads. */
  var links = {};
  all(".toc a").forEach(function (a) { links[a.getAttribute("href").slice(1)] = a; });
  if ("IntersectionObserver" in window && Object.keys(links).length) {
    var now = null;
    var seen = new IntersectionObserver(function (entries) {
      entries.forEach(function (e) {
        if (!e.isIntersecting || !links[e.target.id]) return;
        if (now) now.removeAttribute("aria-current");
        now = links[e.target.id];
        now.setAttribute("aria-current", "true");
      });
    }, { rootMargin: "-60px 0px -75% 0px" });
    Object.keys(links).forEach(function (id) { var e = document.getElementById(id); if (e) seen.observe(e); });
  }

  /* Search. An entry of search.json is [name, what it is, page]. */
  var find = document.querySelector("dialog.find");
  if (!find) return;
  var input = find.querySelector("input"), list = find.querySelector("ul");
  var index = null, chosen = 0;

  /* Words that say nothing about what is wanted, and other words for the same. */
  var empty = " a an the to of in on for with and or is are how do does can i my me it from when what ";
  var like = {
    give: ["add", "set"], take: ["remove", "strip", "add"], remove: ["strip", "delete", "take"], change: ["set"], get: ["read"],
    money: ["cash"], cash: ["money"], hp: ["health"], life: ["health", "alive"], lives: ["health"], heal: ["health"], weapon: ["item"], gun: ["weapon", "item"],
    teleport: ["origin", "place"], position: ["origin"], coordinates: ["origin"], speed: ["velocity", "maxspeed"], fly: ["noclip", "gravity"], freeze: ["frozen", "movetype", "maxspeed"],
    immortal: ["godmode"], invisible: ["render", "alpha"], glow: ["render"], color: ["colour", "render"], colour: ["color", "render"],
    say: ["chat", "print"], message: ["chat", "print", "hud"], text: ["hud", "chat"], tell: ["chat", "print"], write: ["chat", "print"],
    revive: ["respawn"], spawn: ["respawn", "create"], die: ["death", "killed"], dead: ["alive", "death"], kill: ["slay", "killed"], hurt: ["damage"], hit: ["damage", "trace"],
    save: ["storage"], store: ["storage"], database: ["storage"], remember: ["storage"], delay: ["after", "timer"], wait: ["after", "timer"], repeat: ["every", "timer"], loop: ["every", "timer"],
    list: ["all", "players"], name: ["named"], sound: ["emit"], music: ["mp3"], map: ["level"], admin: ["access", "flags"], ban: ["kick"], vip: ["access"]
  };
  function forms(word) { return [word].concat(Object.prototype.hasOwnProperty.call(like, word) ? like[word] : []); }

  /* The smaller the better, -1 for no match: the whole name, its last part, its start, inside. */
  function inName(name, word) {
    var at = name.indexOf(word);
    if (at < 0) return -1;
    var last = name.slice(Math.max(name.lastIndexOf("."), name.lastIndexOf(" ")) + 1);
    return name === word ? 0 : last === word ? 1 : at === 0 ? 2 : last.indexOf(word) === 0 ? 3 : /[a-z0-9]/.test(name[at - 1]) ? 5 : 4;
  }
  /* Where a word begins in the text beside the name. */
  function inText(text, word) {
    for (var at = text.indexOf(word); at >= 0; at = text.indexOf(word, at + 1)) if (!at || !/[a-z0-9]/.test(text[at - 1])) return true;
    return false;
  }
  function search(query, entries) {
    var words = query.toLowerCase().replace(/\(.*$/, "").split(/\s+/).filter(Boolean), whole = words.join(" ");
    var telling = words.filter(function (w) { return empty.indexOf(" " + w + " ") < 0; });
    if (telling.length) words = telling;
    if (!words.length) return [];
    var ask = words.map(forms), found = [], most = 0;
    entries.forEach(function (entry, place) {
      var name = entry[0].toLowerCase(), text = entry[1].toLowerCase(), score = 0, hits = 0;
      ask.forEach(function (same) {
        var best = 99;
        same.forEach(function (word, i) {
          var there = inName(name, word);
          best = Math.min(best, there >= 0 ? there + (i ? 2 : 0) : inText(text, word) ? (i ? 12 : 9) : 99);
        });
        if (best < 99) { hits += 1; score += best; }
      });
      if (name.replace(/\(.*$/, "").trim() === whole) { hits = ask.length; score = -1; }
      if (!hits) return;
      /* A function of ours before names of AMX Mod X and of the console, unless that is what was typed. */
      if (score > 0 && /^(amx mod x|console )/.test(text)) score += 3;
      most = Math.max(most, hits);
      found.push([hits, score, entry[0].length, place, entry]);
    });
    /* Every word, or else as many as there are together. */
    found = found.filter(function (f) { return f[0] === most && (most === words.length || most * 2 > words.length); });
    found.sort(function (a, b) { return a[1] - b[1] || a[2] - b[2] || a[3] - b[3]; });
    return found.slice(0, 40).map(function (f) { return f[4]; });
  }
  window.docsSearch = search;

  function choose(at) {
    var rows = list.children;
    if (!rows.length) return;
    chosen = (at + rows.length) % rows.length;
    for (var i = 0; i < rows.length; i += 1) rows[i].setAttribute("aria-selected", String(i === chosen));
    rows[chosen].scrollIntoView({ block: "nearest" });
  }
  function show() {
    list.textContent = "";
    if (!index) return;
    search(input.value, index).forEach(function (entry) {
      var li = document.createElement("li"), a = document.createElement("a"), small = document.createElement("small");
      a.href = new URL(entry[2], here).href;
      a.textContent = entry[0];
      small.textContent = entry[1];
      a.appendChild(small);
      a.addEventListener("click", function () { find.close(); });
      li.appendChild(a);
      list.appendChild(li);
    });
    if (input.value.trim() && !list.children.length) {
      var none = document.createElement("li");
      none.textContent = "Nothing found. Try one word, for example: money";
      list.appendChild(none);
      return;
    }
    choose(0);
  }
  function open() {
    if (!find.open) find.showModal();
    input.select();
    if (index) return;
    fetch(new URL("search.json", here)).then(function (r) { return r.json(); }).then(function (entries) {
      index = entries;
      show();
    }).catch(function () { list.textContent = "The search list could not be loaded."; });
  }
  all("[data-find]").forEach(function (b) { b.addEventListener("click", open); });
  input.addEventListener("input", show);
  find.addEventListener("click", function (e) { if (e.target === find) find.close(); });
  document.addEventListener("keydown", function (e) {
    var typing = /^(INPUT|TEXTAREA|SELECT)$/.test(e.target.tagName) || e.target.isContentEditable;
    if (find.open) {
      if (e.key === "ArrowDown") { e.preventDefault(); choose(chosen + 1); }
      else if (e.key === "ArrowUp") { e.preventDefault(); choose(chosen - 1); }
      else if (e.key === "Enter") {
        var a = list.children[chosen] && list.children[chosen].querySelector("a");
        if (a) { e.preventDefault(); a.click(); }
      }
    } else if (e.key === "/" && !typing && !e.ctrlKey && !e.metaKey && !e.altKey) { e.preventDefault(); open(); }
  });
})();
