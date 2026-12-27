/* The designer: from what is set on the page to a complete Python plugin and a sketch of it. */
(function () {
  "use strict";
  var text = function (s) { return '"' + s.replace(/\\/g, "\\\\").replace(/"/g, '\\"').replace(/\r?\n/g, "\\n") + '"'; };
  var number = function (v, low, high, other) { v = Number(v); return isFinite(v) ? Math.min(high, Math.max(low, v)) : other; };
  var float = function (v) { return Number.isInteger(v) ? v.toFixed(1) : String(Math.round(v * 100) / 100); };
  var rgb = function (hex) { var n = parseInt(hex.slice(1), 16); return [n >> 16 & 255, n >> 8 & 255, n & 255]; };
  var info = function (id, permissions) {
    return "mod.info(id=" + text(id) + ', version="1.0.0", permissions=[' + permissions.map(text).join(", ") + "])\n";
  };

  /* The lines of a menu: {text, info} with a number, {text} without, {} empty. */
  function items(source) {
    return source.split(/\r?\n/).map(function (l) { return l.trim(); }).filter(Boolean).map(function (line) {
      if (line === "---") return {};
      if (line[0] === "#") return { text: line.slice(1).trim() };
      var at = line.lastIndexOf("|");
      var label = (at < 0 ? line : line.slice(0, at)).trim();
      return { text: label, info: at < 0 ? label : line.slice(at + 1).trim() };
    });
  }
  /* One page of a menu as the server writes it: [text, key, info]. */
  function menuPage(set, page) {
    var all = items(set.items), places = [];
    all.forEach(function (item, at) { if (item.info !== undefined) places.push(at); });
    var pages = Math.max(1, Math.ceil(places.length / set.per));
    page = Math.min(Math.max(0, page), pages - 1);
    var first = page * set.per, last = first + set.per;
    var from = first === 0 ? 0 : places[first], to = last < places.length ? places[last] : all.length;
    var rows = [["\\y" + set.title + (pages > 1 ? " \\r" + (page + 1) + "/" + pages : "")], [""]], key = 0;
    all.slice(from, to).forEach(function (item) {
      if (item.info === undefined) { rows.push([item.text || ""]); return; }
      key += 1;
      rows.push(["\\r" + key + ". \\w" + item.text, key, item.info]);
    });
    if (pages > 1) {
      rows.push([""]);
      rows.push(page > 0 ? ["\\r8. \\wBack", 8] : ["\\d8. Back"]);
      rows.push(page + 1 < pages ? ["\\r9. \\wMore", 9] : ["\\d9. More"]);
    }
    if (set.exit) { if (pages === 1) rows.push([""]); rows.push(["\\r0. \\wExit", 10]); }
    return { rows: rows, page: page };
  }
  function menu(set) {
    var lines = items(set.items).map(function (item) {
      if (item.info !== undefined) return "    menu.add_item(" + text(item.text) + ", " + text(item.info) + ")\n";
      return item.text ? "    menu.add_text(" + text(item.text) + ")\n" : "    menu.add_blank()\n";
    });
    var options = (set.per === 7 ? "" : ", per_page=" + set.per) + (set.exit ? "" : ", allow_exit=False");
    return "from cs16 import mod\n\n" + info("my_menu", ["entities", "menus", "messages"]) +
      "\n\ndef chosen(player, info):\n    if info.startswith(\"weapon_\"):\n        player.give_item(info)\n" +
      "    elif info:  # \"\" when the player left the menu\n        player.chat(f\"You chose {info}\")\n" +
      "\n\n@mod.chat_command(\"/menu\")\ndef show(player, args):\n    menu = mod.menu(" + text(set.title) + ", chosen" + options + ")\n" +
      lines.join("") + "    menu.show(player" + (set.time < 1 ? "" : ", time=" + set.time) + ")\n";
  }
  function hud(set) {
    var color = rgb(set.color).join(", ");
    var own = set.kind === "hud" ? "        channel=" + set.channel + ",\n        rgba=(" + color + ", 255),\n" : "        rgb=(" + color + "),\n";
    return "from cs16 import mod\n\n" + info("my_text", ["messages"]) +
      "\n\n@mod.chat_command(\"/text\")\ndef show(player, args):\n    player." + set.kind + "(\n        " + text(set.text) + ",\n" +
      "        x=" + float(set.x) + ",\n        y=" + float(set.y) + ",\n" + own +
      "        effect=" + set.effect + ",\n        hold=" + float(set.hold) + ",\n    )\n";
  }
  function effect(set) {
    var c = rgb(set.color).join(", "), all = "(" + c + ", " + set.alpha + ")", permission = "vfx", call;
    if (set.kind === "ring") call = "vfx.shockwave_ring(player.origin, radius=" + float(set.size) + ", rgba=" + all + ", life=" + set.life + ", width=" + set.width + ")";
    else if (set.kind === "beam") call = "vfx.laser_beam(player.origin, player.aim_origin, rgba=" + all + ", life=" + set.life + ", width=" + set.width + ", noise=" + set.noise + ")";
    else if (set.kind === "light") call = "vfx.aura_light(player.origin, radius=" + Math.max(1, Math.round(set.size / 10)) + ", rgb=(" + c + "), life=" + set.life + ")";
    else if (set.kind === "implosion") call = "vfx.implosion(player.origin, radius=" + Math.min(255, set.size) + ", count=" + set.width + ", life=" + set.life + ")";
    else {
      permission = "messages";
      call = set.kind === "fade" ? "player.screen_fade(duration=" + float(set.life / 10) + ", rgba=" + all + ")"
        : "player.screen_shake(amplitude=" + float(set.size / 25) + ", duration=" + float(set.life / 10) + ")";
    }
    return "from cs16 import mod" + (permission === "vfx" ? ", vfx" : "") + "\n\n" + info("my_effect", [permission]) +
      "\n\n@mod.chat_command(\"/effect\")\ndef show(player, args):\n    " + call + "\n";
  }
  if (typeof document === "undefined") { globalThis.designer = { menu: menu, menuPage: menuPage, hud: hud, effect: effect }; return; }

  var get = function (id) { return document.getElementById(id); };
  var value = function (id) { return get(id).value; };
  var plugins = {};
  function done(name, code) { plugins[name] = code; get(name + "-code").textContent = code; }
  function follow(names, update) {
    names.forEach(function (id) { get(id).addEventListener("input", update); });
    update();
  }

  /* Menu */
  var page = 0, colors = { y: "#ffd200", r: "#ff3b30", d: "#8a8a8a", w: "#ffffff" };
  function showMenu() {
    var set = { title: value("menu-title"), items: value("menu-items"), per: Math.round(number(value("menu-per"), 1, 7, 7)),
      time: Math.round(number(value("menu-time"), -1, 127, -1)), exit: get("menu-exit").checked };
    var now = menuPage(set, page), view = get("menu-view");
    page = now.page;
    view.textContent = "";
    now.rows.forEach(function (row) {
      var line = document.createElement(row[1] ? "span" : "u"), color = "w";
      row[0].split(/(\\[ywrdR])/).forEach(function (part) {
        if (/^\\[ywrd]$/.test(part)) { color = part[1]; return; }
        var i = document.createElement("i");
        i.style.color = colors[color];
        i.textContent = part === "\\R" ? "\t" : part;
        line.appendChild(i);
      });
      line.appendChild(document.createTextNode("\n"));
      if (row[1]) line.addEventListener("click", function () {
        if (row[1] === 8 || row[1] === 9) { page += row[1] === 8 ? -1 : 1; showMenu(); return; }
        get("menu-told").textContent = row[1] === 10 ? 'The menu closes: chosen(player, "")' : "chosen(player, " + text(row[2]) + ")";
      });
      view.appendChild(line);
    });
    done("menu", menu(set));
  }
  follow(["menu-title", "menu-items", "menu-per", "menu-time", "menu-exit"], showMenu);

  /* Text */
  function showHud() {
    var set = { kind: value("hud-kind"), text: value("hud-text"), x: number(value("hud-x"), -1, 1, -1), y: number(value("hud-y"), -1, 1, 0.24),
      color: value("hud-color"), effect: value("hud-effect"), hold: number(value("hud-hold"), 0.1, 60, 2.5), channel: Math.round(number(value("hud-channel"), 0, 4, 1)) };
    var view = get("hud-view");
    view.className = "text" + (set.kind === "dhud" ? " big" : "");
    view.textContent = set.text;
    view.style.color = set.color;
    view.style.left = set.x < 0 ? "50%" : set.x * 100 + "%";
    view.style.top = set.y < 0 ? "50%" : set.y * 100 + "%";
    view.style.transform = "translate(" + (set.x < 0 ? "-50%" : "0") + ", " + (set.y < 0 ? "-50%" : "0") + ")";
    done("hud", hud(set));
  }
  follow(["hud-kind", "hud-text", "hud-x", "hud-y", "hud-color", "hud-effect", "hud-hold", "hud-channel"], showHud);
  get("hud-screen").addEventListener("click", function (e) {
    var box = this.getBoundingClientRect();
    get("hud-x").value = ((e.clientX - box.left) / box.width).toFixed(2);
    get("hud-y").value = ((e.clientY - box.top) / box.height).toFixed(2);
    showHud();
  });

  /* Effect */
  var fx = {};
  function showEffect() {
    fx = { kind: value("fx-kind"), color: value("fx-color") };
    ["alpha", "size", "width", "life", "noise"].forEach(function (n) { fx[n] = Number(value("fx-" + n)); });
    done("fx", effect(fx));
    if (still) draw(0.45);
  }
  var canvas = get("fx-view"), c = canvas.getContext("2d");
  var still = matchMedia("(prefers-reduced-motion: reduce)").matches;
  function draw(phase) {
    var w = canvas.width, h = canvas.height, x = w / 2, y = h * 0.55, i, at;
    var color = "rgba(" + rgb(fx.color).join(",") + ",", strength = fx.alpha / 255;
    c.setTransform(1, 0, 0, 1, 0, 0);
    c.fillStyle = "#161a13";
    c.fillRect(0, 0, w, h);
    if (fx.kind === "shake") c.translate(Math.sin(phase * 60) * fx.size / 25 * (1 - phase), Math.cos(phase * 47) * fx.size / 25 * (1 - phase));
    c.strokeStyle = "#333b2d";
    c.lineWidth = 1;
    c.beginPath();
    for (i = -8; i <= 8; i += 1) { c.moveTo(x + i * 24, h * 0.35); c.lineTo(x + i * 90, h); }
    for (i = 0; i < 7; i += 1) { at = h * (0.35 + 0.65 * i * i / 36); c.moveTo(0, at); c.lineTo(w, at); }
    c.stroke();
    if (fx.kind === "ring") {
      c.strokeStyle = color + strength * (1 - phase) + ")";
      c.lineWidth = Math.max(1, fx.width / 3);
      c.beginPath();
      c.ellipse(x, y, 4 + phase * fx.size * 0.75, 2 + phase * fx.size * 0.3, 0, 0, 7);
      c.stroke();
    } else if (fx.kind === "beam") {
      c.strokeStyle = color + strength + ")";
      c.lineWidth = Math.max(1, fx.width / 4);
      c.beginPath();
      c.moveTo(60, h * 0.8);
      for (i = 1; i <= 24; i += 1) c.lineTo(60 + i / 24 * (w - 120), h * (0.8 - 0.5 * i / 24) + (i < 24 ? Math.sin(i * 9 + phase * 40) * fx.noise : 0));
      c.stroke();
    } else if (fx.kind === "light") {
      var glow = c.createRadialGradient(x, y, 2, x, y, Math.max(6, fx.size * 0.7 * (1 - phase)));
      glow.addColorStop(0, color + "0.8)");
      glow.addColorStop(1, color + "0)");
      c.fillStyle = glow;
      c.fillRect(0, 0, w, h);
    } else if (fx.kind === "implosion") {
      c.fillStyle = "#ffd98a";
      for (i = 0; i < fx.width; i += 1) {
        at = (1 - phase) * Math.min(255, fx.size) * 0.7;
        c.fillRect(x + Math.cos(i * 2.4) * at, y + Math.sin(i * 2.4) * at * 0.7, 4, 4);
      }
    } else if (fx.kind === "fade") {
      c.fillStyle = color + strength * (1 - phase) + ")";
      c.fillRect(0, 0, w, h);
    }
  }
  follow(["fx-kind", "fx-color", "fx-alpha", "fx-size", "fx-width", "fx-life", "fx-noise"], showEffect);
  if (!still) requestAnimationFrame(function frame(now) {
    draw(now / (100 * Math.max(4, fx.life)) % 1);
    requestAnimationFrame(frame);
  });

  document.querySelectorAll("[data-play]").forEach(function (b) {
    b.addEventListener("click", function () {
      var name = b.getAttribute("data-play");
      try { localStorage.setItem("cs16_playground_import", JSON.stringify({ id: "designer", name: "Designer", code: plugins[name] })); } catch (e) { return; }
      location.href = "../playground/?mod=designer";
    });
  });
})();
