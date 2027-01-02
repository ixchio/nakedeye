// nakedeye's mini page model: just enough DOM for ordinary page scripts to build their
// content. Runs inside QuickJS with no access to anything but the host calls below.
// Host: __parse(html, isFragment, KIT, last id, list to fill) -> last id, __fetch(method, url, body, headersJSON) -> [JSON, text],
// __ask(...the same, is it waited for) -> id, answered through G.__answer(id, JSON, text), __forget(id),
// __cookie(setValueOrNull) -> string, __join(base, rel) -> string, __log(text).
"use strict";
(function () {
  var G = globalThis;
  var NOW = __now0, CLOCK = 0;
  var ids = 0, frames = 0, timers = [], timerSeq = 0, depth = 0, dialogs = [], navTo = null, errors = [];
  // injected: scripts added by scripts, waiting for the host to fetch them. registry: custom elements.
  var FACES = Object.create(null), DRAWN = Object.create(null); // what an html element and a part of a drawing can do, by tag
  var injected = [], byInjected = {}, registry = { __proto__: null }, owned = false, defined = {}, upgrading = null, creating = null;
  var VOID = /^(area|base|br|col|embed|hr|img|input|link|meta|param|source|track|wbr)$/;
  var UNSEEN = { script: 1, style: 1, link: 1, meta: 1, iframe: 1, img: 1, noscript: 1, template: 1 };
  var hasOwn = Object.prototype.hasOwnProperty;
  var RAW = /^(script|style|xmp|noscript|iframe|noembed|noframes)$/;

  function hide(o, k, v) { Object.defineProperty(o, k, { value: v, writable: true, configurable: true, enumerable: false }); }
  function esc(s, attr) {
    s = String(s).replace(/&/g, "&amp;").replace(/\u00a0/g, "&nbsp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
    return attr ? s.replace(/"/g, "&quot;") : s;
  }
  function camel(s) { return s.replace(/-([a-z])/g, function (_, c) { return c.toUpperCase(); }); }
  function kebab(s) { return s.replace(/[A-Z]/g, function (c) { return "-" + c.toLowerCase(); }); }

  // ---------------- events ----------------
  class Event {
    constructor(type, o) {
      if (!arguments.length) throw new TypeError("1 argument required, but only 0 present.");
      o = o || {};
      this.type = String(type); this.bubbles = !!o.bubbles; this.cancelable = !!o.cancelable; this.composed = !!o.composed;
      this.defaultPrevented = false; this.target = this.currentTarget = null; this.eventPhase = 0;
      this.timeStamp = CLOCK; this.isTrusted = false; this._path = [];
    }
    get srcElement() { return this.target; }
    get returnValue() { return !this.defaultPrevented; } set returnValue(v) { if (v === false) this.preventDefault(); }
    get cancelBubble() { return !!this._stop; } set cancelBubble(v) { if (v) this._stop = true; }
    preventDefault() { if (this.cancelable && !this._passive) this.defaultPrevented = true; }
    stopPropagation() { this._stop = true; }
    stopImmediatePropagation() { this._stop = this._imm = true; }
    composedPath() { return this._path.map(function (p) { return p[0]; }); }
    initEvent(t, b, c) { this.type = String(t); this.bubbles = !!b; this.cancelable = !!c; }
  }
  // the kinds: name, what it builds on, its own fields (# a number, ? yes or no, ! anything or null, else text)
  var EVENTS = { "": Event };
  ("Custom  detail!|UI  view! detail# which#|Mouse UI screenX# screenY# clientX# clientY# movementX# movementY# button# buttons# ctrlKey? shiftKey? altKey? metaKey? relatedTarget!|" +
    "Pointer Mouse pointerId# width#1 height#1 pressure# pointerType isPrimary?|Wheel Mouse deltaX# deltaY# deltaZ# deltaMode#|Drag Mouse dataTransfer!|" +
    "Keyboard UI key code location# repeat? isComposing? charCode# keyCode# ctrlKey? shiftKey? altKey? metaKey?|Focus UI relatedTarget!|Input UI data! inputType isComposing? dataTransfer!|Composition UI data|" +
    "Touch UI touches! targetTouches! changedTouches! ctrlKey? shiftKey? altKey? metaKey?|Submit  submitter!|PopState  state!|HashChange  oldURL newURL|Error  message filename lineno# colno# error!|" +
    "Message  data! origin lastEventId source! ports!|Progress  lengthComputable? loaded# total#|Close  code# reason wasClean?|PageTransition  persisted?|Storage  key! oldValue! newValue! url storageArea!|" +
    "Animation  animationName elapsedTime# pseudoElement|Transition  propertyName elapsedTime# pseudoElement|Clipboard  clipboardData!|PromiseRejection  promise! reason!|MediaQueryList  media matches?|" +
    "Toggle  oldState newState|Command  command source!|FormData  formData!|Track  track!|BeforeUnload |SecurityPolicyViolation  blockedURI violatedDirective|DeviceMotion |DeviceOrientation "
  ).split("|").forEach(function (l) {
    var p = l.split(" "), n = p[0] + "Event", own = p.slice(2).map(function (x) {
      var m = /(\w+)([#?!]?)(\d*)/.exec(x);
      return [m[1], m[2] === "#" ? +m[3] : m[2] === "?" ? false : m[2] === "!" ? null : ""];
    });
    EVENTS[p[0]] = class extends EVENTS[p[1]] {
      constructor(t, o) {
        super(...arguments);
        for (var i = 0; i < own.length; i++) { var k = own[i][0], v = o && o[k]; this[k] = v === undefined ? own[i][1] : v; }
      }
    };
    hide(EVENTS[p[0]], "name", n);
  });
  ["x", "page", "offset", "layer"].forEach(function (k, i) {
    ["X", "Y"].forEach(function (d) { Object.defineProperty(EVENTS.Mouse.prototype, i ? k + d : d.toLowerCase(), { configurable: true, get: function () { return this["client" + d]; } }); });
  });
  EVENTS.Mouse.prototype.getModifierState = EVENTS.Keyboard.prototype.getModifierState = function (k) { return !!this[k.replace("Control", "Ctrl").toLowerCase() + "Key"]; };
  ["UI", "Mouse", "Keyboard", "Custom"].forEach(function (k) {
    EVENTS[k].prototype["init" + k + "Event"] = function (t, b, c, d) { this.initEvent(t, b, c); if (k === "Custom") this.detail = d; };
  });
  // an event of the browser's own
  var UP = { bubbles: true, composed: true }, ASK = { bubbles: true, cancelable: true, composed: true };
  function send(x, type, o, kind) { var e = new EVENTS[kind || ""](type, o); e.isTrusted = true; return x.dispatchEvent(e); }
  function early(o) { return !!(o && (o === true || o.capture)); }
  // (bare calls mean the window)
  class EventTarget {
    addEventListener(t, f, o) {
      var self = this || G, L = self._l || (self._l = { __proto__: null }), c = early(o), s = o && o.signal;
      if (!f || s && s.aborted) return;
      L = L[t] || (L[t] = []);
      if (L.some(function (x) { return x.f === f && x.c === c; })) return;
      L.push({ f: f, c: c, once: o && o.once, quiet: o && o.passive });
      if (s) s.addEventListener("abort", function () { self.removeEventListener(t, f, c); });
    }
    removeEventListener(t, f, o) {
      var self = this || G, L = self._l, c = early(o);
      if (L && L[t]) L[t] = L[t].filter(function (x) { return x.f !== f || x.c !== c || !(x.gone = true); });
    }
    dispatchEvent(e) {
      var self = this || G, path = [], n = self, t = self, up, i;
      if (!(e instanceof Event)) throw new TypeError("parameter 1 is not of type 'Event'.");
      if (e.eventPhase || !e.type) throw new DOMException("The event is already being dispatched.", "InvalidStateError");
      // from the inside of a shadow tree an event goes on at its element, which then counts as the target
      for (; n; n = up) {
        path.push([n, t]);
        up = n.parentNode;
        if (n === document) up = e.type === "load" ? null : G;
        else if (n.nodeType === 11 && up) { if (n === self.getRootNode() && !e.composed) break; if (n === t.getRootNode()) t = up; }
        else if (up && up._sr) up = slotted(n) || up;
      }
      var was = G.event; G.event = e;
      e._path = path; e.target = self;
      for (i = path.length; i-- && !e._stop;) if (path[i][0]._l) fire(path[i], e, true);
      for (i = 0; i < path.length && !e._stop; i++) if (!i || e.bubbles || path[i][0] === path[i][1]) fire(path[i], e, false);
      G.event = was;
      e._path = []; e._stop = e._imm = false; e.currentTarget = null; e.eventPhase = 0;
      return !e.defaultPrevented;
    }
  }
  function fire(at, e, c) {
    var x = at[0], k = e.type, L = x._l && x._l[k], h;
    e.currentTarget = x; e.target = at[1]; e.eventPhase = x === at[1] ? 2 : c ? 1 : 3;
    // what an attribute says to do, unless a script has given something else: that has its place in the list
    if (!c && !(L && L.some(function (l) { return !l.f; })) && (h = handler(x, k))) run(h);
    if (L) L.slice().forEach(function (l) {
      if (l.c !== c || l.gone || e._imm) return;
      if (l.once) x.removeEventListener(k, l.f, c);
      e._passive = l.quiet;
      if (!l.f) { if ((h = handler(x, k))) run(h); }
      else if (typeof l.f === "function") call(l.f, x, e);
      else call(l.f.handleEvent, l.f, e);
      e._passive = false;
    });
    function run(h) { if (call(h, x, e) === false) e.preventDefault(); }
  }
  // what there is at x.onclick and its kind: a function that a script put there, or what the attribute says
  function handler(x, k) {
    var o = x._on && x._on[k], code = x._a ? raw(x, "on" + k) : null, f = null;
    if (o && o.code === code) return o.f;
    if (code === null) return (o = Object.getOwnPropertyDescriptor(x, "on" + k)) && o.value || null;
    try { f = new Function("event", "with(document)with(this.form||{})with(this){" + code + "\n}"); } catch (e) { errors.push(String(e)); }
    (x._on || (x._on = {}))[k] = { code: code, f: f };
    return f;
  }
  function call(f, self, a) {
    try { return f.call(self, a); } catch (x) { errors.push(errText(x)); }
  }
  function errText(x) { return x && x.stack ? String(x) + "\n" + x.stack : String(x); }
  var notes = []; // the first few things the page reports as warnings or errors
  function note() {
    if (notes.length < 5) try { notes.push("console: " + Array.prototype.map.call(arguments, function (a) { return a && a.stack ? errText(a) : String(a); }).join(" ").slice(0, 200)); } catch (x) {}
  }

  // ---------------- nodes ----------------
  // where a child sits among its siblings. Remembered, because pages walk lists of thousands one by one.
  function at(p, c) {
    var k = p.childNodes, i = c._i;
    if (k[i] === c) return i;
    return c._i = k[i - 1] === c ? i - 1 : k[i + 1] === c ? i + 1 : k.indexOf(c);
  }
  function beside(n, by) { var p = n.parentNode, i, s; if (!p) return null; i = at(p, n) + by; s = p.childNodes[i]; if (!s) return null; s._i = i; return s; }
  function empty(n) { var k = n.childNodes, old = k.slice(), i = 0; for (k.length = 0; i < old.length; i++) old[i].parentNode = null; if (n._e) n._e.length = 0; turns++; return old; }
  function words(n) { for (var s = "", k = n.childNodes, i = 0, c; i < k.length; i++) { c = k[i]; if (c.nodeType !== 8) s += c.nodeType === 3 ? c._d : words(c); } return s; }
  function path(n) { var p = []; for (; n; n = n.parentNode) p.push(n); return p; }
  // an attribute by its exact, lower-case name
  function raw(e, k) { for (var a = e._a, i = 0; i < a.length; i++) if (a[i][0] === k) return a[i][1]; return null; }
  // Every distinct class="..." is a number (e._k), so "which elements have this class" is a look into a
  // table for each of them. The walking is the host's work: __find(root, rules, how, LIST), __up(node, stop).
  // A rule: [tag or an object of tags, class table, id, attribute, what else to ask]; 0 = anything goes.
  var looks = [], lookOf = new Map(), tables = new Map();
  function look(v) { var k = lookOf.get(v); if (k === undefined) { lookOf.set(v, k = looks.length); looks.push(" " + v.replace(/\s+/g, " ") + " "); } return k; }
  function hasClass(e, c) { return e._k !== undefined && looks[e._k].indexOf(" " + c + " ") >= 0; }
  function table(c) { var h = tables.get(c); if (!h) tables.set(c, h = { c: " " + c + " ", t: [], any: false }); return h; }
  function fresh(h) { for (var i = h.t.length; i < looks.length; i++) h.t.push(looks[i].indexOf(h.c) >= 0 ? (h.any = true) : 0); return h; }
  function mark(e, k, v) {
    turns++;
    if (k === "class") e._k = v === null ? undefined : look(v);
    else if (k === "id") { edits++; if (v === null) e._n = undefined; else known(e._n = v, e); }
    else if (k === "name" && v) known(v, e, true);
  }
  var LIST = Object.create(Array.prototype);
  hide(LIST, "item", function (i) { return this[i] || null; }); hide(LIST, "namedItem", function (v) { return pick(this, v, true); });
  function NodeList() {}
  NodeList.prototype = LIST; hide(LIST, "constructor", NodeList);
  function list(a) { return Object.setPrototypeOf(a, LIST); }
  // how: 1 = only the first, 2 = only children
  function find(root, rules, how) { return __find(root, rules, how, LIST); }
  function all(n, test) { return find(n, [[0, 0, 0, 0, test]], 0); }
  var edits = 0; // how often nodes joined a tree or an id changed
  var turns = 0; // the same, and how often they left it or got another class or name
  // A list that is always as the page is now, like those of getElementsByTagName(): it looks again after each
  // change. (Not without end: long lists that are walked while the page changes would take forever.)
  function live(look, set) {
    var t = list([]), seen = -1, cost = 0;
    function now() {
      if (seen !== turns && cost < 2e7) { var n = look(), i = 0; seen = turns; cost += n.length + 50; for (t.length = 0; i < n.length; i++) t.push(n[i]); }
      return t;
    }
    return new Proxy(t, {
      get: function (_, k) { return now()[k]; }, has: function (_, k) { return k in now(); }, set: set || function (_, k, v) { t[k] = v; return true; },
      ownKeys: function () { return Reflect.ownKeys(now()); }, getOwnPropertyDescriptor: function (_, k) { return Reflect.getOwnPropertyDescriptor(now(), k); },
    });
  }
  var shown = 0; // how often something a person may see joined the page
  var NONE = Object.freeze([]), KINDS = {};
  // (a class that calls super() costs a call for each step: nodes are made by the thousand, so each kind
  // fills itself in)
  function under(C, P) { Object.setPrototypeOf(C, P); Object.setPrototypeOf(C.prototype, P.prototype); }
  // Pages put functions of their own in place of appendChild and its kind, on one element or on all of them.
  // Ours never go through those, so these two do the work.
  function fits(p, c) { if (c === p || p.childNodes === NONE || c.childNodes.length && __up(p, c) === c) throw new DOMException("The new child can't go there.", "HierarchyRequestError"); }
  function put(p, c, ref, gone) {
    fits(p, c);
    if (ref && ref.parentNode !== p) stranger();
    if (ref === c) ref = c.nextSibling;
    var many = null, k = p.childNodes, i, n = 1, j, start, moved = false;
    if (c.nodeType === 11) { many = empty(c); n = many.length; if (!n) { if (gone && gone.length && watchers.length) tell("childList", p, null, gone); return c; } }
    else if (c.parentNode) { moved = owned && c.isConnected; take(c.parentNode, c, true); }
    i = start = ref ? at(p, ref) : -1;
    if (i < 0) i = start = k.length;
    for (j = 0; j < n; j++, i++) {
      var x = many ? many[j] : c;
      x.parentNode = p; x._i = i;
      if (i === k.length) { k.push(x); if (p._e && x.nodeType === 1) p._e.push(x); }
      else { k.splice(i, 0, x); if (p._e && x.nodeType === 1) { var y = x.nextElementSibling; p._e.splice(y ? p._e.indexOf(y) : p._e.length, 0, x); } }
    }
    edits++; turns++;
    if (watchers.length) tell("childList", p, many || [c], gone, k[start - 1], ref);
    if (p._sr) (many || [c]).forEach(function (x) { refill(p._sr, slotOf(x)); });
    if (moved) left(c);
    if (__up(p, null) === document) for (j = 0; j < n; j++) joined(many ? many[j] : c);
    return c;
  }
  function stranger() { throw new DOMException("That node is not a child of this one.", "NotFoundError"); }
  function beyond() { throw new DOMException("There is no such place.", "IndexSizeError"); }
  function take(p, c, moving, quiet) {
    var i = at(p, c), k = p.childNodes, off = owned && !moving && p.isConnected;
    if (i < 0) return c;
    if (i === k.length - 1) k.pop(); else k.splice(i, 1);
    turns++;
    c.parentNode = null;
    if (p._e && c.nodeType === 1) p._e.splice(p._e.indexOf(c), 1);
    if (watchers.length && !quiet) tell("childList", p, null, [c], k[i - 1], k[i]);
    if (p._sr) refill(p._sr, slotOf(c));
    if (off) left(c);
    return c;
  }
  // all that is in p gives way to c
  function trade(p, c) { if (c) fits(p, c); var off = owned && p.isConnected, old = empty(p); if (off) old.forEach(left); put(p, c || new DocumentFragment(), null, old); }
  // the page's own elements hear that they are off the page, and so do those in them
  function left(n) { if (n.nodeType === 1) { if (registry[n.localName]) leave(n); find(n, [[registry]], 0).forEach(leave); } }
  function leave(e) { if (e._up) { callback(e, "disconnectedCallback"); if (e._sr) { e._left = true; e._sr.childNodes.forEach(left); } } }
  function puts(p, a, ref) { for (var i = 0; i < a.length; i++) put(p, a[i] && a[i].nodeType ? a[i] : text(a[i]), ref); }
  // what append(), after() and the like are given, as one node; and the nearest sibling that is not among it
  function several(a) { if (a.length === 1) return a[0] && a[0].nodeType ? a[0] : text(a[0]); var f = new DocumentFragment(); puts(f, a, null); return f; }
  function past(n, a, way) { do n = n[way]; while (n && Array.prototype.indexOf.call(a, n) >= 0); return n; }
  // elements, texts and comments are made by the host, with what every node has as fields of its own
  function text(d) { return __blank(Text.prototype, 3, ++ids, String(d), NONE); }
  function comment(d) { return __blank(Comment.prototype, 8, ++ids, String(d), NONE); }
  // What several kinds have in common. Each has it as its own, as in a browser: pages take it from there, or
  // put something else in its place, kind by kind.
  function mix(C, M) {
    Object.getOwnPropertyNames(M.prototype).forEach(function (k) { if (!hasOwn.call(C.prototype, k)) Object.defineProperty(C.prototype, k, Object.getOwnPropertyDescriptor(M.prototype, k)); });
  }
  // which slot of its element's shadow root a node goes into, by name
  function slotOf(n) { return n.nodeType === 1 && raw(n, "slot") || ""; }
  // (told once, after the script that changed it)
  var refilled = [];
  function refill(r, k) { var s = slotIn(r, k); if (s && refilled.indexOf(s) < 0) { if (!refilled.length) Promise.resolve().then(function () { var q = refilled; refilled = []; q.forEach(function (s) { send(s, "slotchange", { bubbles: true }); }); }); refilled.push(s); } }
  function slotted(n) { var r = n.parentNode && n.parentNode._sr; return r ? slotIn(r, slotOf(n)) : null; }
  function slotIn(r, k) { return find(r, [["slot", 0, 0, 0, function (e) { return (raw(e, "name") || "") === k; }]], 1); }
  class Child {
    get assignedSlot() { var r = this.parentNode && this.parentNode._sr; return r && r.mode === "open" ? slotted(this) : null; }
    get nextElementSibling() { var n = this.nextSibling; while (n && n.nodeType !== 1) n = n.nextSibling; return n; }
    get previousElementSibling() { var n = this.previousSibling; while (n && n.nodeType !== 1) n = n.previousSibling; return n; }
    remove() { if (this.parentNode) take(this.parentNode, this); }
    before() { var p = this.parentNode, r, n; if (!p) return; r = past(this, arguments, "previousSibling"); n = several(arguments); put(p, n, r ? r.nextSibling : p.firstChild); }
    after() { var p = this.parentNode, r; if (!p) return; r = past(this, arguments, "nextSibling"); put(p, several(arguments), r); }
    replaceWith() { var p = this.parentNode, r, n; if (!p) return; r = past(this, arguments, "nextSibling"); n = several(arguments); if (this.parentNode === p) p.replaceChild(n, this); else put(p, n, r); }
  }
  class Node {
    nodeType; parentNode = null; _id = ++ids; _i = 0; childNodes = [];
    constructor(t) { this.nodeType = t; }
    get nodeName() { var t = this.nodeType; return t === 1 ? this.tagName : t === 3 ? "#text" : t === 8 ? "#comment" : t === 9 ? "#document" : "#document-fragment"; }
    get parentElement() { var p = this.parentNode; return p && p.nodeType === 1 ? p : null; }
    get firstChild() { return this.childNodes[0] || null; }
    get lastChild() { return this.childNodes[this.childNodes.length - 1] || null; }
    get nextSibling() { return beside(this, 1); }
    get previousSibling() { return beside(this, -1); }
    get ownerDocument() { return this.nodeType === 9 ? null : document; }
    get isConnected() { return __up(this, null) === document; }
    getRootNode(o) { var n = this; while (n.parentNode && !(n.nodeType === 11 && !(o && o.composed))) n = n.parentNode; return n; }
    hasChildNodes() { return this.childNodes.length > 0; }
    contains(o) { return !!o && __up(o, this) === this; }
    appendChild(c) { return put(this, c, null); }
    insertBefore(c, ref) { return put(this, c, ref); }
    removeChild(c) { if (c.parentNode !== this) stranger(); return take(this, c); }
    replaceChild(n, o) {
      if (o.parentNode !== this) stranger();
      if (n === o) return o;
      fits(this, n);
      var next = o.nextSibling; if (next === n) next = n.nextSibling;
      take(this, o, false, true); put(this, n, next, [o]);
      return o;
    }
    get textContent() {
      if (this.nodeType === 3 || this.nodeType === 8) return this._d;
      return words(this);
    }
    set textContent(v) {
      if (this.nodeType === 3 || this.nodeType === 8) { this.data = v; return; }
      trade(this, v !== "" && v != null && text(v));
    }
    get nodeValue() { var v = this._d; return v === undefined ? null : v; }
    set nodeValue(v) { if (this._d !== undefined) this.data = v; }
    cloneNode(deep) {
      var n = copy(this, deep);
      if (owned) if (inert(this)) n._i = -1; else born(n);
      return n;
    }
    normalize() {
      for (var k = this.childNodes, i = 0, c, n; i < k.length; i++) {
        c = k[i];
        if (c.nodeType !== 3) c.normalize();
        else if (!c._d) { take(this, c); i--; }
        else while ((n = k[i + 1]) && n.nodeType === 3) { if (n._d) c.data += n._d; take(this, n); }
      }
    }
    compareDocumentPosition(o) {
      if (o === this) return 0;
      var a = path(this), b = path(o), i = a.length - 1, j = b.length - 1;
      if (a[i] !== b[j]) return this._id < o._id ? 37 : 35;
      while (i >= 0 && j >= 0 && a[i] === b[j]) { i--; j--; }
      if (i < 0) return 20; if (j < 0) return 10;
      return at(a[i].parentNode, a[i]) < at(b[j].parentNode, b[j]) ? 4 : 2;
    }
    isEqualNode(o) {
      var n = this, k = n.childNodes, face = function (n) { return n.nodeType !== 1 || n.localName + n._a.map(function (a) { return "\n" + a[0] + "=" + a[1]; }).sort().join(""); };
      return !!o && o.nodeType === n.nodeType && o._d === n._d && o.childNodes.length === k.length && face(o) === face(n) && k.every(function (c, i) { return c.isEqualNode(o.childNodes[i]); });
    }
    isSameNode(o) { return o === this; }
  }
  class CharacterData {
    get data() { return this._d; }
    set data(v) { var old = this._d; shown++; this._d = v == null ? "" : String(v); if (watchers.length) tell("characterData", this, null, null, null, null, null, old); }
    get length() { return this._d.length; }
    appendData(s) { this.data += s; }
    insertData(o, s) { this.replaceData(o, 0, s); }
    deleteData(o, n) { this.replaceData(o, n, ""); }
    replaceData(o, n, s) { if (o > this._d.length) beyond(); this.data = this._d.slice(0, o) + s + this._d.slice(o + n); }
    substringData(o, n) { if (o > this._d.length) beyond(); return this._d.slice(o, o + n); }
  }
  class Text {
    constructor(d) { return text(d === undefined ? "" : d); }
    get wholeText() { for (var s = "", n = this; n.previousSibling && n.previousSibling.nodeType === 3;) n = n.previousSibling; for (; n && n.nodeType === 3; n = n.nextSibling) s += n._d; return s; }
    splitText(o) { if (o > this._d.length) beyond(); var t = text(this._d.slice(o)); this.data = this._d.slice(0, o); if (this.parentNode) put(this.parentNode, t, this.nextSibling); return t; }
  }
  class Comment {
    constructor(d) { return comment(d === undefined ? "" : d); }
  }
  under(Node, EventTarget); under(CharacterData, Node); under(Text, CharacterData); under(Comment, CharacterData); mix(CharacterData, Child);
  // Scripts that clean markup borrow getters from Node, so that a page can't fool them. Each gives the
  // field of the same name, which hides it otherwise.
  function field(C, k) {
    Object.defineProperty(C.prototype, k, { configurable: true, enumerable: true, get: function () { return hasOwn.call(this, k) ? this[k] : null; }, set: noop });
  }
  ["nodeType", "parentNode", "childNodes"].forEach(function (k) { field(Node, k); });
  function noop() {}

  var ANY = [[]];
  // the element children: one list that is kept up to date, as in a browser
  function elems(n) { return n._e || (n._e = find(n, ANY, 2)); }
  function walk(n, f) { for (var i = 0; i < n.childNodes.length; i++) { var c = n.childNodes[i]; if (c.nodeType === 1) { if (f(c) === true) return true; if (c.childNodes.length && walk(c, f) === true) return true; } } }
  function named(t) { return function (e) { return e.localName === t; }; }
  // by id: the last answer is kept, and checked before it is used again
  function byId(root, id) {
    if (!hasOwn.call(IDS, id)) return null;
    var seen = root._ids || (root._ids = new Map()), c = seen.get(id), r;
    if (c && (c.e ? c.e._n === id && __up(c.e, null) === root : c.n === edits)) return c.e;
    r = find(root, [[0, 0, id]], 1);
    seen.set(id, { e: r, n: edits });
    return r;
  }

  // What a page reaches by a name alone: `menu` is the element with id="menu", `document.login` the form of
  // that name and `login.user` the field in it. IDS has every name there ever was; what stands behind the
  // window's own things (see __named) asks the function it comes from what a name means now.
  var CALLED = { __proto__: null, form: 1, img: 1, iframe: 1, embed: 1, object: 1 }, IDS = Object.create(function (v) {
    if (v in EventTarget.prototype) return;
    var x = byId(document, v);
    if (!x || x.localName === "iframe") x = called(v) || x;
    return x && x.localName === "iframe" && raw(x, "name") === v ? x.contentWindow : x || undefined;
  });
  function called(v) { return find(document, [[CALLED, 0, 0, "name", function (e) { return raw(e, "name") === v; }]], 1) || undefined; }
  function alias(on, v, get) {
    if (!(v in on)) Object.defineProperty(on, v, { get: get, set: function (x) { Object.defineProperty(this, v, { value: x, writable: true, enumerable: true, configurable: true }); }, configurable: true });
  }
  function known(v, e, named) {
    if (FIELDS[e.localName]) alias(FACES.form, v, function () { return pick(this.elements, v) || undefined; });
    if (!named || CALLED[e.localName]) hide(IDS, v, 1);
    if (named && CALLED[e.localName]) alias(document, v, function () { return called(v); });
  }
  // the one of these elements that has a name, or all of them if it is a group of buttons
  function pick(a, v, one) {
    a = a.filter(function (e) { return e._n === v || raw(e, "name") === v; });
    if (one || a.length < 2) return a[0] || null;
    Object.defineProperty(list(a), "value", { get: function () { return (a.filter(function (e) { return e.checked; })[0] || "").value || ""; }, set: function (v) { a.forEach(function (e) { if (e.value === v) e.checked = true; }); } });
    return a;
  }
  function byName(a, groups) {
    a.forEach(function (e) { [e._n, raw(e, "name")].forEach(function (v) { if (v && (!(v in a) || groups && hasOwn.call(a, v))) hide(a, v, v in a ? pick(a, v) : e); }); });
    if (groups) hide(a, "namedItem", function (v) { return pick(a, v); });
    return a;
  }

  // How big a thing is, roughly: scripts pick a layout by it (the one for phones, if they are told that the
  // page is 100 pixels wide). A block is as wide as the window; words, buttons and pictures are small. All of
  // them are low and at the top: what waits until it can be seen does not wait.
  var SMALL = /^(a|abbr|b|button|canvas|cite|code|em|i|iframe|img|input|label|li|option|path|picture|select|small|span|strong|svg|sub|sup|td|th|time|u|video)$/;
  var WIDTH = /(?:^|;)\s*width:\s*(\d+)px/, HEIGHT = /(?:^|;)\s*height:\s*(\d+)px/;
  function size(e, k, R) { var m = R.exec(raw(e, "style")) || /^(\d+)$/.exec(raw(e, k)); return m ? +m[1] : 0; }
  function wide(e) { return size(e, "width", WIDTH) || (SMALL.test(e.localName) ? 100 : 1280); }
  function high(e) { return size(e, "height", HEIGHT) || 20; }

  class Parent {
    append() { put(this, several(arguments), null); }
    prepend() { var n = several(arguments); put(this, n, this.firstChild); }
    replaceChildren() { trade(this, several(arguments)); }
    get children() { return elems(this); }
    get childElementCount() { return elems(this).length; }
    get firstElementChild() { return elems(this)[0] || null; }
    get lastElementChild() { var e = elems(this); return e[e.length - 1] || null; }
    get adoptedStyleSheets() { return this._sheets || (this._sheets = []); }
    set adoptedStyleSheets(v) { this._sheets = v; }
    querySelector(s) { var f = compile(s); return f.id && this.nodeType === 9 ? byId(this, f.id) : select(this, f, 1); }
    querySelectorAll(s) { return select(this, compile(s), 0); }
    getElementsByTagName(t) { var n = this, r = (t = String(t).toLowerCase()) === "*" ? ANY : [[t]]; return live(function () { return find(n, r, 0); }); }
    getElementsByTagNameNS(_, t) { return this.getElementsByTagName(t); }
    getElementsByClassName(c) {
      var n = this, cs = String(c).split(/\s+/).filter(Boolean), h;
      if (cs.length) h = table(cs[0]), h = { h: [h], r: [[0, h.t, 0, 0, cs[1] ? function (e) { return cs.every(function (x) { return hasClass(e, x); }); } : 0]] };
      return h ? live(function () { return select(n, h, 0); }) : list([]);
    }
    getElementsByName(nm) { var n = this; return live(function () { return find(n, [[0, 0, 0, "name", function (e) { return raw(e, "name") === nm; }]], 0); }); }
  }
  function select(root, f, how) {
    for (var h = f.h, i = 0; i < h.length; i++) fresh(h[i]);
    if (i === 1 && f.r.length === 1 && !h[0].any) return how ? null : list([]);
    scope = root;
    return find(root, f.r, how);
  }
  var scope = null; // what :scope is
  function canvas2d(el) {
    var stub, noop = function () { return stub; };
    stub = new Proxy({ canvas: el, measureText: function (t) { return { width: String(t).length * 7 }; }, getImageData: function (x, y, w, h) { return { width: w, height: h, data: new Uint8ClampedArray(Math.min(w * h * 4, 4e6) || 0) }; } }, { get: function (t, k) { return k in t ? t[k] : typeof k === "string" && k !== "then" ? noop : undefined; } });
    return stub;
  }

  class DocumentFragment extends Node {
    constructor() { super(11); }
    getElementById(id) { return byId(this, String(id)); }
    get innerHTML() { return this.childNodes.map(ser).join(""); }
    set innerHTML(h) { h = build(h, 1); trade(this, loose(h)); bear(this, h); }
  }

  mix(DocumentFragment, Parent);

  // (a shadow root hangs on its element without being one of its children)
  class ShadowRoot extends DocumentFragment {}
  var ROOTS = [], LATER = [];
  function attach(host, f) {
    Object.setPrototypeOf(f, ShadowRoot.prototype); f.mode = f.mode || "open"; f.host = host; f.parentNode = host; host._sr = f; ROOTS.push(f);
    if (!host.isConnected) LATER.push(f);
  }

  function attribute(k, v, e) { return { name: k, localName: k, value: v, nodeName: k, nodeValue: v, textContent: v, nodeType: 2, prefix: null, namespaceURI: null, specified: true, ownerElement: e }; }

  class ClassList {
    constructor(e) { this.e = e; }
    _g() { return (this.e.getAttribute("class") || "").split(/\s+/).filter(function (c, i, all) { return c && all.indexOf(c) === i; }); }
    _s(a) { this.e.setAttribute("class", a.join(" ")); }
    contains(c) { return hasClass(this.e, c); }
    add() { for (var i = 0, old = raw(this.e, "class") || "", v = /^\s|\s\s|\s$/.test(old) ? this._g().join(" ") : old, c; i < arguments.length; i++) { c = String(arguments[i]); if ((" " + v + " ").indexOf(" " + c + " ") < 0) v = v ? v + " " + c : c; } if (v !== old) this.value = v; }
    remove() { var r = Array.from(arguments, String), e = this.e; if (r.some(function (c) { return hasClass(e, c); })) this._s(this._g().filter(function (c) { return r.indexOf(c) < 0; })); }
    toggle(c, f) { var has = this.contains(c); if (f === undefined) f = !has; if (f) this.add(c); else this.remove(c); return f; }
    replace(a, b) { var done; if (!this.contains(a)) return false; this._s(this._g().map(function (c) { return c === a ? b : c; }).filter(function (c) { return c !== b || !done && (done = true); })); return true; }
    item(i) { return this._g()[i] || null; }
    get length() { return this._g().length; }
    get value() { return this.e.getAttribute("class") || ""; } set value(v) { this.e.setAttribute("class", v); }
    entries() { return this._g().entries(); } keys() { return this._g().keys(); } values() { return this._g().values(); }
    supports() { return true; }
    toString() { return this.value; }
    forEach(f) { this._g().forEach(f); }
    [Symbol.iterator]() { return this._g()[Symbol.iterator](); }
  }

  function parseStyle(s) {
    var m = {};
    String(s || "").split(/;(?![^(]*\))/).forEach(function (d) { var i = d.indexOf(":"); if (i > 0) m[d.slice(0, i).trim().toLowerCase()] = d.slice(i + 1).trim(); });
    return m;
  }
  function styleOf(e) {
    var text = null, m = {};
    function read() { var t = e.getAttribute("style"); if (t !== text) { text = t; m = parseStyle(t); } return m; }
    function write() { text = Object.keys(m).map(function (k) { return k + ": " + m[k] + ";"; }).join(" "); e.setAttribute("style", text); }
    var api = {
      getPropertyValue: function (k) { return read()[k] || ""; },
      setProperty: function (k, v, pr) { read(); if (v === "" || v == null) { if (!(k in m)) return; delete m[k]; } else { v = String(v).trim() + (pr ? " !important" : ""); if (m[k] === v) return; m[k] = v; } write(); },
      removeProperty: function (k) { var o = read()[k] || ""; if (k in m) { delete m[k]; write(); } return o; },
      getPropertyPriority: function () { return ""; },
      item: function (i) { return Object.keys(read())[i] || ""; },
      get length() { return Object.keys(read()).length; },
      get cssText() { return e.getAttribute("style") || ""; },
      set cssText(v) { m = parseStyle(v); write(); },
    };
    return new Proxy(api, {
      get: function (t, k) { if (k in t) return t[k]; if (typeof k !== "string") return undefined; return t.getPropertyValue(kebab(k)); },
      set: function (t, k, v) { if (k === "cssText") { t.cssText = v; return true; } t.setProperty(kebab(String(k)), v == null ? "" : String(v)); return true; },
      has: function (t, k) { return k in t || typeof k === "string" && /^[a-z][a-zA-Z]*$/.test(k); },
    });
  }

  // (an attribute is set and taken away here, by its lower-case name)
  function give(e, k, v) {
    var a = e._a, old = null, i = 0;
    v = String(v);
    while (i < a.length && a[i][0] !== k) i++;
    if (i < a.length) { old = a[i][1]; a[i][1] = v; } else a.push([k, v]);
    if (k === "id" || k === "class" || k === "name") mark(e, k, v);
    if (watchers.length) tell("attributes", e, null, null, null, null, k, old);
    if (e._up) attrChanged(e, k, old, v);
    else if (k === "src" && e.localName === "script" && e.isConnected) runScript(e);
  }
  function drop(e, k) {
    var old = raw(e, k);
    if (old === null) return;
    e._a = e._a.filter(function (a) { return a[0] !== k; }); mark(e, k, null);
    if (watchers.length) tell("attributes", e, null, null, null, null, k, old);
    if (e._up) attrChanged(e, k, old, null);
  }
  var UPPER = Object.create(null), FIELDS = { __proto__: null, input: 1, select: 1, textarea: 1, button: 1, fieldset: 1, output: 1 };
  function copy(o, deep) {
    var n;
    if (o.nodeType === 3) return text(o._d);
    if (o.nodeType === 8) return comment(o._d);
    if (o.nodeType === 11) n = document.createDocumentFragment();
    else { n = make(o.localName, !registry[o.localName] && Object.getPrototypeOf(o)); n._ns = o._ns; n._started = o._started; n._a = o._a.map(function (a) { return [a[0], a[1]]; }); n._k = o._k; n._n = o._n; if ("_v" in o) n._v = o._v; if (o._content) (n._content = copy(o._content, true))._i = -1; }
    if (deep) o.childNodes.forEach(function (c, i) { c = copy(c, true); c.parentNode = n; c._i = i; n.childNodes.push(c); });
    return n;
  }
  function make(tag, P) { return __blank(P || FACES[tag] || HTMLElement.prototype, 1, ++ids, tag); }
  var TYPES = /^(button|checkbox|color|date|datetime-local|email|file|hidden|image|month|number|password|radio|range|reset|search|submit|tel|time|url|week)$/;
  // Everything elements can do. What only some of them can moves on to those, see KINDS.
  class Element extends Node {
    constructor() {
      // a custom element's class calls super(): hand it the element being upgraded or created
      if (upgrading) { var u = upgrading; upgrading = null; return u; }
      var tag = creating; creating = null;
      for (var k in registry) if (!tag && registry[k].ctor === new.target) tag = k;
      return make(tag || "unknown", new.target.prototype);
    }
    get tagName() { var t = this.localName; return UPPER[t] || (UPPER[t] = t.toUpperCase()); }
    get attributes() {
      var e = this, a = list(this._a.map(function (a) { return attribute(a[0], a[1], e); }));
      a.forEach(function (x) { x._in = a; if (!(x.name in a)) a[x.name] = x; });
      a.getNamedItem = function (k) { return a.filter(function (x) { return x.name === String(k).toLowerCase(); })[0] || null; };
      return a;
    }
    getAttribute(k) { var v = raw(this, k), l; return v !== null || (l = String(k).toLowerCase()) === k ? v : raw(this, l); }
    setAttribute(k, v) { give(this, String(k).toLowerCase(), v); }
    removeAttribute(k) { drop(this, String(k).toLowerCase()); }
    getAttributeNames() { return this._a.map(function (a) { return a[0]; }); }
    get relList() { var e = this; return { supports: function () { return true; }, contains: function (t) { return (e.getAttribute("rel") || "").split(/\s+/).indexOf(t) >= 0; }, add: function () {}, remove: function () {} }; }
    get contentDocument() { return this.localName === "iframe" ? this._doc || (this._doc = newDocument()) : null; }
    get contentWindow() { if (this.localName !== "iframe") return null; var d = this.contentDocument; return this._win || (this._win = { document: d, location: d.location, navigator: G.navigator, parent: G, top: G, postMessage: noop, addEventListener: noop, removeEventListener: noop }); }
    getContext(t) { return this.localName === "canvas" && t === "2d" ? this._ctx || (this._ctx = canvas2d(this)) : null; } canPlayType() { return ""; } play() { return Promise.resolve(); } pause() {} load() {}
    showModal() { var f = "button,input,select,textarea,a[href],[tabindex]"; this.setAttribute("open", ""); this._modal = true; f = this.querySelector("[autofocus]") || this.querySelector(f); if (f) f.focus(); } show() { this.setAttribute("open", ""); this._modal = false; }
    close(v) { var x = this; if (raw(x, "open") === null) return; if (v !== undefined) x.returnValue = v; x.removeAttribute("open"); later(function () { send(x, "close"); }); }
    showPopover() { popped(this, true); } hidePopover() { popped(this, false); }
    togglePopover(f) { popped(this, typeof f === "boolean" ? f : !this._pop); return !!this._pop; }
    setPointerCapture() {} releasePointerCapture() {} getAnimations() { return []; }
    hasAttribute(k) { return this.getAttribute(k) !== null; }
    hasAttributes() { return this._a.length > 0; }
    toggleAttribute(k, f) { var h = this.hasAttribute(k); if (f === undefined) f = !h; if (!f) this.removeAttribute(k); else if (!h) this.setAttribute(k, ""); return !!f; }
    getAttributeNS(_, k) { return this.getAttribute(k); }
    setAttributeNS(_, k, v) { this.setAttribute(k, v); }
    removeAttributeNS(_, k) { this.removeAttribute(k); }
    get classList() { return this._cl || (this._cl = new ClassList(this)); }
    set classList(v) { this.setAttribute("class", v); }
    get style() { return this._st || (this._st = styleOf(this)); }
    set style(v) { this.setAttribute("style", v); }
    get dataset() {
      var e = this;
      return e._ds || (e._ds = new Proxy({}, {
        get: function (_, k) { return typeof k === "string" ? e.getAttribute("data-" + kebab(k)) ?? undefined : undefined; },
        set: function (_, k, v) { e.setAttribute("data-" + kebab(String(k)), v); return true; },
        deleteProperty: function (_, k) { e.removeAttribute("data-" + kebab(String(k))); return true; },
        has: function (_, k) { return e.hasAttribute("data-" + kebab(String(k))); },
        ownKeys: function () { return e._a.filter(function (a) { return a[0].indexOf("data-") === 0; }).map(function (a) { return camel(a[0].slice(5)); }); },
        getOwnPropertyDescriptor: function (_, k) { var v = e.getAttribute("data-" + kebab(String(k))); return v === null ? undefined : { value: v, enumerable: true, configurable: true, writable: true }; },
      }));
    }
    get innerHTML() { return VOID.test(this.localName) ? "" : (this.localName === "template" ? this.content : this).childNodes.map(ser).join(""); }
    set innerHTML(h) {
      var into = this.localName === "template" ? this.content : this;
      if (RAW.test(this.localName)) { this.textContent = h; return; }
      if (this.localName === "textarea" || this.localName === "title") h = String(h).replace(/</g, "&lt;");
      h = build(h, within(this)); trade(into, loose(h)); bear(into, h);
    }
    get outerHTML() { return ser(this); }
    set outerHTML(h) { var p = this.parentNode; if (!p) return; h = build(h, within(p)); p.replaceChild(loose(h), this); bear(p, h); }
    get innerText() { return this.textContent; }
    set innerText(v) { this.textContent = v; }
    get outerText() { return this.textContent; }
    insertAdjacentHTML(pos, h) { ins(this, pos, String(h)); }
    insertAdjacentElement(pos, n) { return ins(this, pos, [n]) || null; }
    insertAdjacentText(pos, t) { ins(this, pos, [text(t)]); }
    matches(s) { scope = this; return compile(s)(this); }
    webkitMatchesSelector(s) { return this.matches(s); }
    closest(s) { var m = compile(s), n = scope = this; while (n && n.nodeType === 1) { if (m(n)) return n; n = n.parentNode; } return null; }
    getBoundingClientRect() { var w = wide(this), h = high(this); return { x: 0, y: 0, top: 0, left: 0, right: w, bottom: h, width: w, height: h }; }
    getClientRects() { return [this.getBoundingClientRect()]; }
    get offsetWidth() { return wide(this); } get offsetHeight() { return high(this); } get offsetTop() { return 0; } get offsetLeft() { return 0; }
    get clientWidth() { return wide(this); } get clientHeight() { return this.localName === "html" ? 800 : high(this); } get scrollWidth() { return wide(this); } get scrollHeight() { return high(this); }
    get offsetParent() { var b = document.body; return this === b || this === document.documentElement || !this.isConnected ? null : b; }
    focus() {
      var was = document._focus, n = this.localName;
      if (was === this || !this.isConnected || this.disabled || !(FIELDS[n] || raw(this, "tabindex") !== null || (n === "a" || n === "area") && raw(this, "href") !== null || n === "iframe" || n === "summary" || this.isContentEditable)) return;
      if (was) was.blur();
      document._focus = this; send(this, "focus", { composed: true }, "Focus"); send(this, "focusin", UP, "Focus");
    }
    blur() { if (document._focus === this) { document._focus = null; send(this, "blur", { composed: true }, "Focus"); send(this, "focusout", UP, "Focus"); } }
    scrollIntoView() {} scrollTo() {} scroll() {} select() {}
    animate() { return { finished: Promise.resolve(), cancel: function () {}, play: function () {}, pause: function () {}, onfinish: null }; }
    attachShadow(o) { var f = this._sr; if (f) trade(f); else { f = new ShadowRoot(); f.mode = o && o.mode || "open"; attach(this, f); } return f; }
    get shadowRoot() { var f = this._sr; return f && f.mode === "open" ? f : null; }
    get href() { var h = this.getAttribute("href"); return h == null ? "" : __join(location.href, h); }
    set href(v) { this.setAttribute("href", v); }
    get src() { var h = this.getAttribute("src"); return h == null ? "" : __join(location.href, h); }
    set src(v) { this.setAttribute("src", v); }
    get action() { return __join(location.href, this.getAttribute("action") || ""); }
    set action(v) { this.setAttribute("action", v); }
get type() {
      var t = (raw(this, "type") || "").toLowerCase(), n = this.localName;
      return n === "button" ? /^(reset|button)$/.test(t) ? t : "submit" : n === "input" ? TYPES.test(t) ? t : "text" : n === "select" ? this.multiple ? "select-multiple" : "select-one" : n;
    }
    set type(v) { this.setAttribute("type", v); }
    get value() {
      var t = this.localName;
      if (t === "select") { var o = choices(this)[this.selectedIndex]; return o ? o.value : ""; }
      if (t === "option") { var v = raw(this, "value"); return v === null ? this.text : v; }
      if ("_v" in this) return this._v;
      if (t === "textarea") return this.textContent;
      var a = this.getAttribute("value"); return a === null ? (this.type === "checkbox" || this.type === "radio" ? "on" : "") : a;
    }
    set value(v) {
      v = v == null ? "" : String(v);
      var t = this.type;
      if (this.localName === "select") { this.selectedIndex = choices(this).findIndex(function (o) { return o.value === v; }); return; }
      if (/^(checkbox|radio|hidden|submit|button|reset|image|option)$/.test(t)) give(this, "value", v);
      else this._v = t === "number" && !/^-?\d*\.?\d+(e[-+]?\d+)?$/i.test(v) ? "" : t === "textarea" ? v : v.replace(/[\r\n]/g, "");
    }
    get defaultValue() { return this.textContent; } set defaultValue(v) { this.textContent = v; }
    get options() {
      var s = this, t;
      if (s._opts) return s._opts;
      // (scripts fill a list by options[i] = new Option(..), and empty it by options.length = 0)
      t = live(function () { return choices(s); }, function (t, k, v) {
        var o = choices(s), i = o.length;
        if (k === "length") { while (i > v) take(o[--i].parentNode, o[i]); while (i++ < v) put(s, make("option"), null); }
        else if (k === "selectedIndex") s.selectedIndex = v;
        else if (!/^\d+$/.test(k)) t[k] = v;
        else if (o[k]) { if (v) o[k].parentNode.replaceChild(v, o[k]); else take(o[k].parentNode, o[k]); }
        else if (v) { while (i++ < k) put(s, make("option"), null); put(s, v, null); }
        return true;
      });
      hide(t, "add", function (o, before) { s.add(o, before); }); hide(t, "remove", function (i) { s.remove(i); });
      return Object.defineProperty(s._opts = t, "selectedIndex", { get: function () { return s.selectedIndex; }, configurable: true });
    }
    // (one is always chosen in a list that shows one, unless a script said so; of several the last one counts)
    get selectedIndex() {
      var o = choices(this), one = !this.multiple, i;
      if (!one) return o.findIndex(chosen);
      i = o.findLastIndex(chosen);
      return i >= 0 || this._none === o.length ? i : o.findIndex(function (x) { return !x.disabled; });
    }
    set selectedIndex(i) { var o = choices(this); o.forEach(function (o, j) { o._s = i === j; }); this._none = o[i] ? -1 : o.length; }
    get selectedOptions() { var i = this.selectedIndex; return choices(this).filter(this.multiple ? chosen : function (_, j) { return i === j; }); }
    get form() { var n = this.parentNode; while (n && n.localName !== "form") n = n.parentNode; if (!n && this.getAttribute("form")) n = document.getElementById(this.getAttribute("form")); return n || null; }
    get elements() { return byName(find(this, [[FIELDS, 0, 0, 0, function (e) { return !/^image$/i.test(raw(e, "type")); }]], 0), true); }
    get labels() { var id = this.id; return id ? find(document, [["label", 0, 0, "for", function (e) { return raw(e, "for") === id; }]], 0) : []; }
    get content() { if (this.localName !== "template") return this.getAttribute("content") || ""; if (!this._content) (this._content = document.createDocumentFragment())._i = -1; return this._content; } set content(v) { this.setAttribute("content", v); }
    get tabIndex() { var v = parseInt(raw(this, "tabindex")), n = this.localName; return v === v ? v : /^(button|iframe|input|object|select|textarea|audio|video|a|area)$/.test(n) ? 0 : -1; }
    set tabIndex(v) { this.setAttribute("tabindex", v); }
    get validity() { return { valid: true }; }
    checkValidity() { return true; } reportValidity() { return true; } setCustomValidity() {}
    reset() { if (send(this, "reset", { bubbles: true, cancelable: true })) this.elements.forEach(function (c) { delete c._v; delete c._c; if (c.options) c.options.forEach(function (o) { delete o._s; }); }); }
    submit() { submitForm(this, null, false); }
    requestSubmit(b) { submitForm(this, b || null, true); }
    click() { press(this, false); }
  }
  field(Element, "localName");
  "protocol host hostname port pathname search hash origin".split(" ").forEach(function (k) {
    Object.defineProperty(Element.prototype, k, { configurable: true,
      get: function () { var h = raw(this, "href"); if (h === null) return k === "protocol" ? ":" : ""; var p = urlOf(__join(loc.href, h)); return p ? p[k] : ""; },
      set: function (v) { var h = raw(this, "href"), p = h !== null && urlOf(__join(loc.href, h)); if (p) this.setAttribute("href", altered(p, k, v)); else hide(this, k, v); },
    });
  });

  // What real elements have and pages measure, ask about or call while they build themselves.
  // Nothing is laid out here, so sizes are stand-ins and nothing is ever scrolled.
  var SVG = "http://www.w3.org/2000/svg", XHTML = "http://www.w3.org/1999/xhtml", MATHML = "http://www.w3.org/1998/Math/MathML";
  function choices(s) { return find(s, [["option"]], 0); }
  function chosen(o) { return "_s" in o ? o._s : raw(o, "selected") !== null; }
  function is(e, tags) { return tags.indexOf(" " + e.localName + " ") >= 0; }
  function own(e, k, v) { Object.defineProperty(e, k, { value: v, writable: true, configurable: true, enumerable: true }); }
  // a row or cell less, or one more
  function strike(l, i) { if (i === -1) { if (!l.length) return; i = l.length - 1; } if (!l[i]) beyond(); take(l[i].parentNode, l[i]); }
  function enter(l, i, tag, into) {
    var n = make(tag);
    if (i === undefined || i === -1) i = l.length;
    if (i < 0 || i > l.length) beyond();
    if (into.localName === "table" && !l.length) into = into.tBodies[into.tBodies.length - 1] || put(into, make("tbody"), null);
    return i < l.length ? put(l[i].parentNode, n, l[i]) : put(into, n, null);
  }
  function kids(e, tags) { return list(elems(e).filter(function (c) { return is(c, tags); })); }
  Object.defineProperties(Element.prototype, Object.getOwnPropertyDescriptors({
    get scrollTop() { return 0; }, set scrollTop(v) {}, get scrollLeft() { return 0; }, set scrollLeft(v) {},
    get clientTop() { return 0; }, get clientLeft() { return 0; },
    scrollBy: noop, scrollIntoViewIfNeeded: noop, requestPointerLock: noop,
    requestFullscreen: function () { return Promise.resolve(); },
    hasPointerCapture: function () { return false; }, checkVisibility: function () { return true; },
    get namespaceURI() { for (var n = this; n && n.nodeType === 1; n = n.parentNode) { if (n._ns) return n._ns; if (n !== this && n.localName === "foreignobject") break; if (n.localName === "svg") return SVG; if (n.localName === "math") return MATHML; } return XHTML; },
    get prefix() { return null; },
    get contentEditable() { return this.getAttribute("contenteditable") || "inherit"; }, set contentEditable(v) { this.setAttribute("contenteditable", v); },
    get isContentEditable() { var v = this.getAttribute("contenteditable"); return v !== null ? v !== "false" : !!(this.parentElement && this.parentElement.isContentEditable); },
    getAttributeNode: function (k) { return this.attributes.getNamedItem(k); },
    setAttributeNode: function (a) { var old = this.getAttributeNode(a.name); this.setAttribute(a.name, a.value); return old; },
    // (taken out of the list it came from too: pages empty that one in a loop)
    removeAttributeNode: function (a) { var l = a._in, i = l ? l.indexOf(a) : -1; if (i >= 0) l.splice(i, 1); this.removeAttribute(a.name); return a; },
    hasAttributeNS: function (_, k) { return this.hasAttribute(k); },
    assignedNodes: function (o) {
      var r = this.getRootNode(), k = raw(this, "name") || "", a = NONE;
      if (r.host && slotIn(r, k) === this) a = r.host.childNodes.filter(function (n) { return n.nodeType !== 8 && slotOf(n) === k; });
      if (!o || !o.flatten) return a.slice();
      return (a.length ? a : this.childNodes).reduce(function (out, n) { return out.concat(n.localName === "slot" && n.getRootNode().host ? n.assignedNodes(o) : n); }, []);
    },
    assignedElements: function (o) { return this.assignedNodes(o).filter(function (n) { return n.nodeType === 1; }); },
    attachInternals: function () { var t = function () { return true; }; return { shadowRoot: this.shadowRoot || null, states: new Set(), form: null, labels: [], willValidate: true, validity: { valid: true }, validationMessage: "", setFormValue: noop, setValidity: noop, checkValidity: t, reportValidity: t }; },
    // images, video, canvas
    get complete() { return true; },
    get naturalWidth() { return this.width; }, get naturalHeight() { return this.height; },
    get currentSrc() { return this.src; },
    decode: function () { return Promise.resolve(); },
    get paused() { return true; },
    get currentTime() { return 0; }, set currentTime(v) {},
    get readyState() { return 0; },
    get textTracks() { return quiet({ length: 0 }); },
    toDataURL: function () { return "data:,"; }, toBlob: function (f) { later(function () { f(null); }); },
    // forms, text boxes, tables
    get checked() { return "_c" in this ? this._c : raw(this, "checked") !== null; }, set checked(v) { this._c = !!v; },
    get selected() { var s = this.closest("select"); return s && !s.multiple ? choices(s)[s.selectedIndex] === this : chosen(this); },
    set selected(v) { var s = this.closest("select"); if (v && s && !s.multiple) s.selectedIndex = choices(s).indexOf(this); else this._s = !!v; },
    get text() { var t = this.textContent; return this.localName === "option" ? t.trim().replace(/\s+/g, " ") : t; }, set text(v) { this.textContent = v; },
    get label() { return raw(this, "label") || this.text; }, set label(v) { give(this, "label", v); },
    get index() { var s = this.closest("select"); return s ? choices(s).indexOf(this) : 0; },
    get control() { var id = raw(this, "for"); return id !== null ? document.getElementById(id) : find(this, [[FIELDS]], 1); },
    get list() { var id = raw(this, "list"); return id === null ? null : document.getElementById(id); },
    get files() { return this.type === "file" ? list([]) : null; },
    get valueAsNumber() { return this.value === "" ? NaN : +this.value; }, set valueAsNumber(v) { this.value = v; },
    get textLength() { return this.value.length; },
    get willValidate() { return true; },
    namedItem: function (n) { return choices(this).filter(function (o) { return raw(o, "name") === n || o.id === n; })[0] || null; },
    item: function (i) { return choices(this)[i] || null; },
    get length() { if (this.localName !== "form") return choices(this).length; var n = this.elements.length; places(n); return n; },
    set length(v) { this.options.length = v; },
    add: function (o, before) { if (typeof before === "number") before = choices(this)[before]; put(before ? before.parentNode : this, o, before || null); },
    get selectionStart() { return this.value.length; }, set selectionStart(v) {},
    get selectionEnd() { return this.value.length; }, set selectionEnd(v) {},
    setSelectionRange: noop, setRangeText: function (v) { this.value = v; },
    get rows() { var t = this; return find(t, [["tr", 0, 0, 0, function (r) { r = r.parentNode; return r === t || t.localName === "table" && r.parentNode === t; }]], 0); },
    get cells() { return kids(this, " td th "); },
    get tBodies() { return kids(this, " tbody "); },
    get tHead() { return kids(this, " thead ")[0] || null; }, get tFoot() { return kids(this, " tfoot ")[0] || null; }, get caption() { return kids(this, " caption ")[0] || null; },
    get cellIndex() { var p = this.parentNode; return p ? kids(p, " td th ").indexOf(this) : -1; },
    get rowIndex() { var t = this.closest("table"); return t ? t.rows.indexOf(this) : -1; },
    get sectionRowIndex() { var p = this.parentNode; return p && p.rows ? p.rows.indexOf(this) : -1; },
    deleteRow: function (i) { strike(this.rows, i); }, deleteCell: function (i) { strike(this.cells, i); },
    insertRow: function (i) { var l = this.rows, n = l.length; return enter(l, i, "tr", n ? l[n - 1].parentNode : this); },
    insertCell: function (i) { return enter(this.cells, i, "td", this); },
    // drawings (chart libraries measure their labels)
    getBBox: function () { return { x: 0, y: 0, width: 100, height: 20 }; },
    getComputedTextLength: function () { return 100; }, getTotalLength: function () { return 100; },
    getPointAtLength: function () { return { x: 0, y: 0 }; },
    get transform() { var l = { numberOfItems: 0, length: 0, consolidate: function () { return null; } }; return { baseVal: l, animVal: l }; },
    get viewBox() { var v = (raw(this, "viewbox") || "").split(/[\s,]+/).map(Number), b = { x: v[0] || 0, y: v[1] || 0, width: v[2] || 0, height: v[3] || 0 }; return { baseVal: b, animVal: b }; },
    getCTM: function () { return new DOMMatrix(); }, getScreenCTM: function () { return new DOMMatrix(); },
    createSVGPoint: function () { return new DOMPoint(); },
    get ownerSVGElement() { var n = this.parentElement; while (n && n.localName !== "svg") n = n.parentElement; return n; },
    // a <style>'s rules, for scripts that add them one by one
    get sheet() { return (this.localName === "style" || /stylesheet/i.test(this.getAttribute("rel"))) && this.isConnected ? this._css || (this._css = new CSSStyleSheet(this)) : null; },
  }));
  function DOMMatrix() { this.a = this.d = this.m11 = this.m22 = this.m33 = this.m44 = 1; this.b = this.c = this.e = this.f = this.m41 = this.m42 = 0; this.is2D = this.isIdentity = true; }
  function DOMPoint(x, y, z, w) { this.x = x || 0; this.y = y || 0; this.z = z || 0; this.w = w === undefined ? 1 : w; this.matrixTransform = function () { return this; }; }

  // Pages ask an element what it has to find out what it is, so each kind has its own and nothing else.
  // A word is something from Element above, which moves here, or an attribute: "name" is a text, "!name"
  // yes or no, "#name~20" a number and what it is when not given, "?name" null when not given, "%name" and
  // "$name" the lengths and links of drawings; "name=attr" if it has another name there.
  var MOVED = {};
  function reflect(w) {
    var m = /^([!#?%$]?)([^=~]+)(=?)([^~]*)~?(.*)/.exec(w), h = m[1], a = m[4] || m[2].toLowerCase(), not = h === "?" ? null : m[5];
    return [m[2], !h && !m[3] && Object.getOwnPropertyDescriptor(Element.prototype, m[2]) || { configurable: true, enumerable: true,
      get: h === "!" ? function () { return raw(this, a) !== null; } : h === "#" ? function () { var v = parseInt(raw(this, a)); return v === v ? v : +not || 0; }
        : h === "%" ? function () { var v = { value: parseFloat(raw(this, a)) || 0 }; return { baseVal: v, animVal: v }; } : h === "$" ? function () { var e = this; return { get baseVal() { return raw(e, a) || raw(e, "xlink:" + a) || ""; }, set baseVal(v) { give(e, a, v); }, get animVal() { return this.baseVal; } }; }
        : function () { var v = raw(this, a); return v === null ? not : v; },
      set: h === "!" ? function (v) { if (v) give(this, a, ""); else drop(this, a); } : function (v) { if (v === null && h === "?") drop(this, a); else give(this, a, v); } }];
  }
  function face(P, words) { words.split(" ").forEach(function (w) { if (w) { var m = MOVED[w] || (MOVED[w] = reflect(w)); Object.defineProperty(P, m[0], m[1]); } }); }
  face(Element.prototype, "id className=class ?role slot " + "Atomic AutoComplete Busy Checked Current Description Disabled Expanded HasPopup Hidden Invalid Label Level Live Modal MultiSelectable Orientation Placeholder PosInSet Pressed ReadOnly Required RoleDescription RowCount RowIndex Selected SetSize Sort ValueMax ValueMin ValueNow ValueText".replace(/\w+/g, function (n) { return "?aria" + n + "=aria-" + n.toLowerCase(); }));
  MOVED = {};
  mix(Element, Parent); mix(Element, Child);
  class HTMLElement extends Element {}
  class SVGElement extends Element {}
  face(HTMLElement.prototype, "title lang dir !hidden accessKey draggable spellcheck translate autocapitalize inputMode enterKeyHint nonce !autofocus !inert ?popover tabIndex contentEditable isContentEditable offsetWidth offsetHeight offsetTop offsetLeft offsetParent innerText outerText click focus blur style dataset attachInternals showPopover hidePopover togglePopover");
  face(SVGElement.prototype, "$className=class style dataset tabIndex focus blur ownerSVGElement viewportElement nonce !autofocus");
  Object.defineProperty(SVGElement.prototype, "tagName", { get: function () { return this.localName; }, configurable: true });
  var HANDLERS = "abort blur change click close contextmenu copy cut dblclick drag dragend dragover dragstart drop error focus input invalid keydown keypress keyup load mousedown mouseenter mouseleave mousemove mouseout mouseover mouseup paste pointerdown pointermove pointerup reset resize scroll select submit toggle transitionend wheel".split(" ");
  var ONS = {};
  HANDLERS.forEach(function (k) {
    ONS["on" + k] = {
      configurable: true, enumerable: true, get: function () { return handler(this, k); },
      // (its place among the listeners is where the first one came)
      set: function (f) {
        f = typeof f === "function" ? f : null;
        (this._on || (this._on = {}))[k] = { code: this._a ? raw(this, "on" + k) : null, f: f };
        var L = this._l || (this._l = { __proto__: null }); L = L[k] || (L[k] = []);
        if (f && !L.some(function (l) { return !l.f; })) L.push({ f: null, c: false });
      },
    };
  });
  function handlers(P) { Object.defineProperties(P, ONS); }
  handlers(HTMLElement.prototype); handlers(SVGElement.prototype);
  // "Name:tags>Kind it builds on  what it has"
  function kinds(before, base, by, all) {
    all.forEach(function (l) {
      var m = /^(\w+):?([^> ]*)>?(\w*) ?(.*)/.exec(l), n = before + m[1] + "Element", B = m[3] ? KINDS[before + m[3] + "Element"] : base, P;
      function C() { return Reflect.construct(Element, [], new.target || C); }
      Object.setPrototypeOf(C, B); P = C.prototype = Object.create(B.prototype); hide(P, "constructor", C); hide(P, Symbol.toStringTag, n); hide(C, "name", n);
      face(P, m[4]);
      (m[2] || m[1].toLowerCase()).split(",").forEach(function (t) { by[t] = P; });
      KINDS[n] = C;
    });
  }
  var PARTS = "protocol host hostname port pathname search hash origin", FIELD = "!disabled form name labels validity willValidate validationMessage checkValidity reportValidity setCustomValidity ",
    TYPED = FIELD + "placeholder !readOnly !required autocomplete #maxLength~-1 #minLength~-1 type value select selectionStart selectionEnd selectionDirection setSelectionRange setRangeText ";
  kinds("HTML", HTMLElement, FACES, [
    "Anchor:a href target download ping rel relList hreflang type= text referrerPolicy name " + PARTS, "Area href target download rel relList alt coords shape " + PARTS, "Base href target",
    "Media src currentSrc ?crossOrigin preload !autoplay !loop !controls paused currentTime readyState textTracks play pause load canPlayType", "Audio>Media", "Video>Media #width #height poster !playsInline",
    "Body", "BR", "Button " + FIELD + "formAction formMethod formTarget type value=", "Canvas #width~300 #height~150 getContext toDataURL toBlob", "Data value=", "DataList options", "Details !open name",
    "Dialog !open show showModal close", "Div align", "DList:dl", "Embed src type= width height", "FieldSet " + FIELD + "elements type",
    "Form acceptCharset=accept-charset action autocomplete~on enctype~application/x-www-form-urlencoded method~get name !noValidate target rel elements length submit requestSubmit reset checkValidity reportValidity",
    "Frame", "FrameSet", "Head", "Heading:h1,h2,h3,h4,h5,h6", "HR", "Html", "IFrame src srcdoc name sandbox allow !allowFullscreen width height referrerPolicy loading~auto contentDocument contentWindow",
    "Image:img alt src srcset sizes ?crossOrigin useMap #width #height naturalWidth naturalHeight complete currentSrc referrerPolicy decoding~auto loading~auto fetchPriority~auto decode name",
    "Input " + TYPED + "accept alt checked !defaultChecked=checked defaultValue=value files #height #width list max min !multiple pattern #size~20 src step valueAsNumber formAction formMethod formTarget",
    "Label form htmlFor=for control", "Legend form", "LI #value", "Link href ?crossOrigin rel relList media integrity hreflang type= sizes imageSrcset imageSizes referrerPolicy !disabled fetchPriority~auto as sheet", "Map name", "Menu",
    "Meta name httpEquiv=http-equiv content= media", "Meter #value #min #max~1 #low #high #optimum labels", "Mod:ins,del cite dateTime", "Object data type= name form width height contentDocument contentWindow", "OList:ol !reversed #start~1 type=",
    "OptGroup !disabled label=", "Option !disabled form label !defaultSelected=selected selected value text index", "Output htmlFor=for form name defaultValue value labels", "Paragraph:p align", "Param name value=", "Picture", "Pre",
    "Progress #value #max~1 labels", "Quote:q,blockquote cite", "Script src type= !noModule !async !defer ?crossOrigin text integrity referrerPolicy fetchPriority~auto charset",
    "Select " + FIELD + "autocomplete !multiple !required #size type options length add item namedItem selectedOptions selectedIndex value", "Slot name assignedNodes assignedElements",
    "Source src type= srcset sizes media #width #height", "Span", "Style media type= sheet", "Table caption tHead tFoot tBodies rows insertRow deleteRow", "TableCaption:caption", "TableCell:td,th #colSpan~1 #rowSpan~1 headers cellIndex scope abbr",
    "TableCol:col,colgroup #span~1", "TableRow:tr rowIndex sectionRowIndex cells insertCell deleteCell", "TableSection:tbody,thead,tfoot rows insertRow deleteRow", "Template content", "TextArea " + TYPED + "#cols~20 #rows~2 wrap textLength defaultValue",
    "Time dateTime", "Title text", "Track kind src srclang label= !default", "UList:ul type=", "Unknown:?"]);
  kinds("SVG", SVGElement, DRAWN, ["Graphics getBBox getCTM getScreenCTM transform", "Geometry>Graphics getTotalLength getPointAtLength", "TextContent>Graphics getComputedTextLength", "SVG>Graphics createSVGPoint viewBox %x %y %width %height",
    "A>Graphics $href", "Circle>Geometry %cx %cy %r", "Defs>Graphics", "Ellipse>Geometry", "ForeignObject>Graphics", "G>Graphics", "Image>Graphics $href %x %y %width %height", "Line>Geometry", "LinearGradient", "Marker", "Mask", "Path>Geometry", "Pattern", "Polygon>Geometry", "Polyline>Geometry",
    "RadialGradient", "Rect>Geometry %x %y %width %height", "Stop", "Style media type= sheet", "Symbol>Graphics", "Text>TextContent", "Title", "TSpan>TextContent", "Use>Graphics $href %x %y %width %height"]);
  // (what moved is gone from the elements that do not have it)
  Object.keys(MOVED).forEach(function (w) { delete Element.prototype[w]; });
  MOVED = null;
  Object.assign(KINDS.HTMLMediaElement.prototype, { muted: false, volume: 1, playbackRate: 1, duration: NaN, ended: false, error: null, srcObject: null });
  // form[0], form[1]...
  function places(n) { for (var i = 0; i < n; i++) (function (i) { alias(FACES.form, i, function () { return this.elements[i]; }); })(i); }
  places(8);
  hide(FACES.a, "toString", function () { return this.href; }); hide(FACES.area, "toString", FACES.a.toString);
  FACES.select.remove = function (i) { if (arguments.length) { i = choices(this)[i]; if (i) i.remove(); } else Element.prototype.remove.call(this); };

  // ---------------- style sheets scripts write to (CSS-in-JS) ----------------
  // What they write is put back into the page when it is read, so hidden stays hidden.
  function splitRules(text) {
    var out = [], depth = 0, from = 0, q = "";
    function cut(to) { var r = text.slice(from, to).trim(); if (r) out.push(r); from = to; }
    for (var i = 0; i < text.length; i++) {
      var c = text[i];
      if (c === "\\") i++;
      else if (q) { if (c === q) q = ""; }
      else if (c === '"' || c === "'") q = c;
      else if (c === "/" && text[i + 1] === "*") { var end = text.indexOf("*/", i + 2); i = end < 0 ? text.length : end + 1; }
      else if (c === "{") depth++;
      else if (c === "}") { if (--depth <= 0) { depth = 0; cut(i + 1); } }
      else if (c === ";" && !depth) cut(i + 1);
    }
    cut(text.length);
    return out;
  }
  function cssRule(text) {
    var at = text.indexOf("{"), r = { type: 1, cssText: text, selectorText: at < 0 ? "" : text.slice(0, at).trim() };
    Object.defineProperty(r, "style", { get: function () { return styleOf({ getAttribute: function () { return r.cssText.slice(r.cssText.indexOf("{") + 1, r.cssText.lastIndexOf("}")); }, setAttribute: function (_, v) { r.cssText = r.selectorText + " { " + v + " }"; sheets++; } }); } });
    return r;
  }
  var sheets = 0; // how often any sheet was written
  class CSSStyleSheet {
    constructor() { var owner = arguments[0]; this.ownerNode = owner && owner.nodeType ? owner : null; this.disabled = false; this.href = null; this._r = list([]); this._text = ""; }
    get cssRules() {
      var n = this.ownerNode;
      if (n && n.localName === "style") { var t = n.textContent; if (t !== this._text) { this._text = t; this._r = list(splitRules(t).map(cssRule)); this._wrote = false; } }
      return this._r;
    }
    get rules() { return this.cssRules; }
    insertRule(text, i) { var r = this.cssRules; i = i || 0; r.splice(i, 0, cssRule(String(text))); this._wrote = true; return i; }
    addRule(sel, body, i) { this.insertRule(sel + " { " + body + " }", i === undefined ? this.cssRules.length : i); return -1; }
    deleteRule(i) { this.cssRules.splice(i || 0, 1); this._wrote = true; }
    removeRule(i) { this.deleteRule(i); }
    replaceSync(text) { this._r = list(splitRules(String(text)).map(cssRule)); this._wrote = true; }
    replace(text) { this.replaceSync(text); return Promise.resolve(this); }
  }
  function sheetText(sheet) { return sheet.cssRules.map(function (r) { return r.cssText; }).join("\n").replace(/<\//g, "<\\/"); }

  // ---------------- ranges and the selection ----------------
  function indexIn(n) { return n.parentNode ? at(n.parentNode, n) : 0; }
  class Range {
    constructor() { this.startContainer = this.endContainer = document; this.startOffset = this.endOffset = 0; }
    get collapsed() { return this.startContainer === this.endContainer && this.startOffset === this.endOffset; }
    get commonAncestorContainer() { var n = this.startContainer; while (n && !n.contains(this.endContainer)) n = n.parentNode; return n || document; }
    setStart(n, o) { this.startContainer = n; this.startOffset = o; }
    setEnd(n, o) { this.endContainer = n; this.endOffset = o; }
    setStartBefore(n) { this.setStart(n.parentNode, indexIn(n)); }
    setStartAfter(n) { this.setStart(n.parentNode, indexIn(n) + 1); }
    setEndBefore(n) { this.setEnd(n.parentNode, indexIn(n)); }
    setEndAfter(n) { this.setEnd(n.parentNode, indexIn(n) + 1); }
    selectNode(n) { this.setStartBefore(n); this.setEndAfter(n); }
    selectNodeContents(n) { this.setStart(n, 0); this.setEnd(n, n.nodeType === 3 ? n._d.length : n.childNodes.length); }
    collapse(toStart) { if (toStart) this.setEnd(this.startContainer, this.startOffset); else this.setStart(this.endContainer, this.endOffset); }
    cloneRange() { return Object.assign(new Range(), this); }
    toString() { return words(this.cloneContents()); }
    _cut(out) {
      var a = this.startContainer, b = this.endContainer, i = this.startOffset, j = this.endOffset, n = this.commonAncestorContainer, f;
      if (this.collapsed) return new DocumentFragment();
      if (n._d === undefined) f = between(n, a, i, b, j, out); else { f = new DocumentFragment(); put(f, part(n, n, i, n, j, out), null); }
      if (out) {
        // (what it began in stays there in part: it goes on behind that)
        if (!a.contains(b)) { while (!a.parentNode.contains(b)) a = a.parentNode; i = indexIn(a) + 1; a = a.parentNode; }
        this.setStart(a, i); this.setEnd(a, i);
      }
      return f;
    }
    cloneContents() { return born(this._cut(false)); } extractContents() { return this._cut(true); } deleteContents() { empty(this._cut(true)); }
    insertNode(n) { var c = this.startContainer, o = this.startOffset, t = c._d !== undefined; put(t ? c.parentNode : c, n, t ? c.splitText(o) : c.childNodes[o] || null); }
    surroundContents(n) { var f = this.extractContents(); trade(n); this.insertNode(n); put(n, f, null); this.selectNode(n); }
    detach() {}
    createContextualFragment(h) { var f = new DocumentFragment(); puts(f, lively(build(h, 1)), null); return born(f); }
    getBoundingClientRect() { var n = this.commonAncestorContainer; while (n && n.nodeType !== 1) n = n.parentNode; return (n || document.documentElement).getBoundingClientRect(); }
    getClientRects() { return [this.getBoundingClientRect()]; }
  }
  // What n holds from place i in a to place j in b, as copies or (out) taken away. No a: from its start; no b: to its end.
  function between(n, a, i, b, j, out) {
    var f = new DocumentFragment(), k = n.childNodes.slice(), x = a === n ? i : 0, y = b === n ? j : k.length, in_ = function (e) { return function (c) { return c.contains(e); }; };
    if (a && a !== n) x = k.findIndex(in_(a));
    if (b && b !== n) y = k.findIndex(in_(b)) + 1;
    for (; x < y; x++) put(f, part(k[x], a && k[x].contains(a) ? a : null, i, b && k[x].contains(b) ? b : null, j, out), null);
    return f;
  }
  function part(c, a, i, b, j, out) {
    var d;
    if (!a && !b) return out ? c : copy(c, true);
    d = copy(c, false);
    if (c._d === undefined) put(d, between(c, a, i, b, j, out), null);
    else { i = a ? i : 0; j = b ? j : c.length; d._d = c._d.slice(i, j); if (out) c.replaceData(i, j - i, ""); }
    return d;
  }
  function selection() {
    var s = { rangeCount: 0, isCollapsed: true, type: "None", anchorNode: null, focusNode: null, anchorOffset: 0, focusOffset: 0, toString: function () { return ""; }, getRangeAt: function () { return new Range(); }, containsNode: function () { return false; } };
    "removeAllRanges addRange removeRange collapse collapseToStart collapseToEnd extend selectAllChildren setBaseAndExtent setPosition empty deleteFromDocument modify".split(" ").forEach(function (k) { s[k] = noop; });
    return s;
  }

  // puts nodes before, after or at either end of an element
  function ins(el, pos, ns) {
    pos = String(pos).toLowerCase();
    var out = /^(beforebegin|afterend)$/.test(pos), p = out ? el.parentNode : el, ref = pos === "beforebegin" ? el : pos === "afterend" ? el.nextSibling : pos === "afterbegin" ? el.firstChild : null;
    if (!/^(before|after)(begin|end)$/.test(pos)) throw new DOMException("No such place: " + pos, "SyntaxError");
    if (typeof ns !== "string") return p && put(p, ns[0], ref);
    if (!p) throw new DOMException("There is nothing around it.", "NoModificationAllowedError");
    ns = build(ns, within(p)); put(p, loose(ns), ref); bear(p, ns);
  }

  // a form or link aimed at a frame of the page loads there, not here
  function framed(name) { var found = false; if (name) walk(document, function (e) { if (e.localName === "iframe" && e.getAttribute("name") === name) return (found = true); }); return found; }
  var acting = false; // set once the person clicks, types or submits
  // A click, and what comes of it. Real ones are the person's.
  function press(x, real) {
    if (x.disabled && FIELDS[x.localName]) return;
    var e = new EVENTS.Pointer("click", { bubbles: true, cancelable: true, composed: true, detail: 1, pointerType: real ? "mouse" : "" });
    var a = x.closest("a[href],area[href],button,input,label,summary"), n = a && a.localName, t = a && a.type, was, form, c;
    e.isTrusted = real;
    if (n === "input" && (t === "checkbox" || t === "radio")) {
      form = a.form || document;
      was = t === "radio" ? all(form, function (r) { return r !== a && r.type === t && r.name === a.name && r.checked; })[0] || a.checked : a.checked;
      if (t === "radio") { if (was.nodeType) was.checked = false; a.checked = true; }
      else a.checked = !was;
      if (!x.dispatchEvent(e)) { a.checked = was === true; if (was.nodeType) was.checked = true; }
      else if (was !== true || t !== "radio") { send(a, "input", UP); send(a, "change", { bubbles: true }); }
      return;
    }
    if (!x.dispatchEvent(e) || !a || a.disabled && FIELDS[n]) return;
    if (n === "a" || n === "area") { c = raw(a, "href"); if (/^javascript:/i.test(c)) { if (!/^javascript:(void\b|;|$)/i.test(c)) try { (0, eval)(decodeURIComponent(c.slice(11))); } catch (y) { errors.push(errText(y)); } } else if (!framed(raw(a, "target"))) visit(__join(location.href, c)); return; }
    if (n === "label") { c = a.control; if (c && c !== x && !c.contains(x)) press(c, real); return; }
    if (n === "summary") { c = a.parentNode; if (c && c.localName === "details") c.toggleAttribute("open"); return; }
    c = document.getElementById(raw(a, "popovertarget") || raw(a, "commandfor") || "");
    if (c) { order(c, a, raw(a, "command") || (raw(a, "popovertargetaction") || "toggle") + "-popover"); return; }
    form = a.form;
    if (!form) return;
    if (t === "submit" || t === "image") submitForm(form, a, true);
    else if (t === "reset") form.reset();
  }
  // what a button with popovertarget or commandfor asks of an element
  function order(c, by, what) {
    if (raw(by, "command") !== null && !send(c, "command", { cancelable: true, command: what, source: by }, "Command")) return;
    if (what === "show-modal") c.showModal();
    else if (what === "close" || what === "request-close") c.close(by.value);
    else if (/^(show|hide|toggle)-popover$/.test(what)) c[what.replace("-p", "P")]();
  }
  function popped(x, open) {
    if (raw(x, "popover") === null) throw new DOMException("Not a popover.", "NotSupportedError");
    if (!x._pop === !open) return;
    var s = { oldState: open ? "closed" : "open", newState: open ? "open" : "closed", cancelable: open };
    if (!send(x, "beforetoggle", s, "Toggle") && open) return;
    x._pop = open; shown++; edits++;
    later(function () { send(x, "toggle", s, "Toggle"); });
  }
  function submitForm(form, submitter, events) {
    if (events) {
      if (!send(form, "submit", { bubbles: true, cancelable: true, composed: true, submitter: submitter }, "Submit")) return;
    }
    if (framed(submitter && submitter.getAttribute("formtarget") || form.getAttribute("target"))) return;
    var pairs = formPairs(form, submitter), m = (form.getAttribute("method") || "get").toLowerCase();
    navTo = { url: form.action || location.href, method: m === "post" ? "post" : "get", body: pairs };
  }
  function formPairs(form, submitter) {
    var out = [];
    form.elements.forEach(function (c) {
      if (!c.name || c.disabled) return;
      var t = c.type;
      if (c.localName === "button" || t === "submit" || t === "image" || t === "reset" || t === "button") { if (c === submitter) out.push([c.name, c.value]); return; }
      if ((t === "checkbox" || t === "radio") && !c.checked) return;
      if (t === "file") return;
      out.push([c.name, c.value]);
    });
    return out;
  }

  // ---------------- selectors ----------------
  // A selector becomes a test for one element, with what __find needs to look for it: the rules (.r, one
  // for each part between commas) and the class tables in them (.h).
  var cache = new Map();
  function bad(sel) { throw new DOMException("'" + sel + "' is not a valid selector.", "SyntaxError"); }
  function compile(sel) {
    var f = cache.get(sel), h = [];
    if (f) return f;
    // (an escaped number becomes the letter it stands for, and only what has a meaning keeps its backslash)
    var text = String(sel).replace(/\\([0-9a-f]{1,6})\s?/gi, function (_, n) {
      n = parseInt(n, 16); n = String.fromCodePoint(n && n < 0x110000 ? n : 0xfffd);
      return (/[\w\x80-\uffff-]/.test(n) ? "" : "\\") + n;
    }).trim(), groups = splitTop(text, ",").map(function (g) { return parseComplex(g.trim(), sel); });
    function test(g) { return g.length > 1 ? function (e) { return matchComplex(g, e, g.length - 1); } : g[0].m; }
    var tests = groups.map(test);
    f = tests.length > 1 ? function (e) { for (var i = 0; i < tests.length; i++) if (tests[i](e)) return true; return false; } : function (e) { return tests[0](e); };
    f.r = groups.map(function (g, i) { var m = g[g.length - 1].m; if (m.h) h.push(m.h); return [m.t, m.h && m.h.t, m.n, m.a, g.length > 1 || m.more ? tests[i] : 0]; });
    f.h = h;
    if (/^#[\w-]+$/.test(text)) f.id = text.slice(1);
    cache.set(sel, f);
    return f;
  }
  function splitTop(s, ch) {
    var out = [], depth = 0, q = null, cur = "";
    for (var i = 0; i < s.length; i++) {
      var c = s[i];
      if (c === "\\") { cur += c + (s[++i] || ""); continue; }
      if (q) { if (c === q) q = null; cur += c; continue; }
      if (c === '"' || c === "'") q = c;
      else if (c === "(" || c === "[") depth++;
      else if (c === ")" || c === "]") depth--;
      if (c === ch && depth === 0) { out.push(cur); cur = ""; continue; }
      cur += c;
    }
    out.push(cur);
    return out;
  }
  function parseComplex(s, sel) {
    // returns [{c: combinator, m: compound-matcher}] left to right
    var parts = [], comb = " ", buf = "", depth = 0, q = null;
    function push() { if (buf.trim()) { parts.push({ c: comb, m: compound(buf.trim(), sel) }); comb = " "; } buf = ""; }
    for (var i = 0; i < s.length; i++) {
      var c = s[i];
      if (c === "\\") { buf += c + (s[++i] || ""); continue; }
      if (q) { buf += c; if (c === q) q = null; continue; }
      if (c === '"' || c === "'") { q = c; buf += c; continue; }
      if (c === "(" || c === "[") depth++;
      if (c === ")" || c === "]") depth--;
      if (depth === 0 && (c === ">" || c === "+" || c === "~")) { push(); if (!parts.length || comb !== " ") bad(sel); comb = c; continue; }
      if (depth === 0 && /\s/.test(c)) { push(); continue; }
      buf += c;
    }
    push();
    if (!parts.length || comb !== " ") bad(sel);
    return parts;
  }
  function compound(s, sel) {
    var tests = [], t, h, id, a, more = 0, re = /^(\*|[\w-]+)|#((?:[\w-]|[^\x00-\x7f]|\\.)+)|\.((?:[\w-]|[^\x00-\x7f]|\\.)+)|\[\s*((?:[\w:-]|[^\x00-\x7f]|\\.)+)\s*(?:([~|^$*]?=)\s*(?:"((?:[^"\\]|\\[^])*)"|'((?:[^'\\]|\\[^])*)'|((?:[^\]\s"'\\]|\\.)+))\s*(i|s)?)?\s*\]|:(:?[\w-]+)(\(?)/yi, m;
    var i = 0;
    while (i < s.length) {
      re.lastIndex = i; m = re.exec(s);
      if (!m) bad(sel);
      i = re.lastIndex;
      if (m[1]) { if (m[1] !== "*") tests.push(named(t = m[1].toLowerCase())); }
      else if (m[2]) { if (id) more++; tests.push(idTest(id = plain(m[2]))); }
      else if (m[3]) { m = table(plain(m[3])); if (h) more++; else h = m; tests.push(classTest(m)); }
      else if (m[4]) { if (a || m[5]) more++; tests.push(attrTest(a = plain(m[4]).toLowerCase(), m[5], plain(m[6] ?? m[7] ?? m[8] ?? ""), m[9] && m[9].toLowerCase() === "i")); }
      else {
        var arg, from = i, depth = 1, q = 0;
        if (m[11]) { for (; depth && i < s.length; i++) { var c = s[i]; if (c === "\\") i++; else if (q) { if (c === q) q = 0; } else if (c === '"' || c === "'") q = c; else if (c === "(") depth++; else if (c === ")") depth--; } if (depth) bad(sel); arg = s.slice(from, i - 1); }
        more++; tests.push(pseudo(m[10].toLowerCase(), arg, sel));
      }
    }
    var f = function (e) { for (var j = 0; j < tests.length; j++) if (!tests[j](e)) return false; return true; };
    f.t = t; f.h = h; f.n = id; f.a = a; f.more = more;
    return f;
  }
  function plain(s) { return s.replace(/\\([^])/g, "$1"); }
  function idTest(id) { return function (e) { return e._n === id; }; }
  function classTest(h) { return function (e) { var k = e._k; return k !== undefined && !!(k < h.t.length ? h : fresh(h)).t[k]; }; }
  function attrTest(k, op, v, ci) {
    return function (e) {
      var a = e.getAttribute(k);
      if (a === null) return false;
      if (!op) return true;
      if (ci) { a = a.toLowerCase(); v = String(v).toLowerCase(); }
      switch (op) {
        case "=": return a === v;
        case "~=": return a.split(/\s+/).indexOf(v) >= 0;
        case "|=": return a === v || a.indexOf(v + "-") === 0;
        case "^=": return v !== "" && a.indexOf(v) === 0;
        case "$=": return v !== "" && a.slice(-v.length) === v;
        case "*=": return v !== "" && a.indexOf(v) >= 0;
      }
      return false;
    };
  }
  function nth(arg, idx) {
    arg = String(arg).replace(/\s/g, "").toLowerCase();
    if (arg === "odd") arg = "2n+1"; if (arg === "even") arg = "2n";
    var m = /^([+-]?\d*)n([+-]\d+)?$/.exec(arg);
    if (!m) return idx === +arg;
    var a = m[1] === "" || m[1] === "+" ? 1 : m[1] === "-" ? -1 : +m[1], b = +(m[2] || 0);
    if (a === 0) return idx === b;
    return (idx - b) / a >= 0 && (idx - b) % a === 0;
  }
  // (in order, because an element asks about its neighbors one after the other)
  function place(e) { var k = elems(e.parentNode), i = k._at || 0; if (k[i] !== e && k[++i] !== e) i = k.indexOf(e); return k._at = i; }
  // what is never true here, and what is not for elements: everything else is a mistake, which libraries count on hearing about
  var NEVER = /^:|^(hover|focus|focus-within|focus-visible|active|visited|target|target-within|autofill|-webkit-autofill|placeholder-shown|default|indeterminate|invalid|user-invalid|valid|user-valid|in-range|out-of-range|read-only|read-write|fullscreen|current|past|future|playing|paused|seeking|stalled|muted|lang|dir|host|host-context|before|after|first-line|first-letter|state|picture-in-picture)$/;
  function pseudo(p, arg, sel) {
    switch (p) {
      case "not": { var f = compile(arg); return function (e) { return !f(e); }; }
      case "is": case "where": case "matches": { var g = compile(arg); return g; }
      case "has": { var h = compile(arg.replace(/^\s*>/, "")), how = /^\s*>/.test(arg) ? 3 : 1; return function (e) { var was = scope, r = select(e, h, how); scope = was; return !!r; }; }
      case "first-child": return function (e) { return !e.previousElementSibling; };
      case "last-child": return function (e) { return !e.nextElementSibling; };
      case "only-child": return function (e) { return !e.previousElementSibling && !e.nextElementSibling; };
      case "nth-child": return function (e) { return e.parentNode && nth(arg, place(e) + 1); };
      case "nth-last-child": return function (e) { return e.parentNode && nth(arg, elems(e.parentNode).length - place(e)); };
      case "first-of-type": return function (e) { return !e.parentNode || elems(e.parentNode).filter(function (x) { return x.localName === e.localName; })[0] === e; };
      case "last-of-type": return function (e) { var s = e.parentNode ? elems(e.parentNode).filter(function (x) { return x.localName === e.localName; }) : [e]; return s[s.length - 1] === e; };
      case "nth-of-type": return function (e) { var s = e.parentNode ? elems(e.parentNode).filter(function (x) { return x.localName === e.localName; }) : [e]; return nth(arg, s.indexOf(e) + 1); };
      case "checked": return function (e) { return e.localName === "option" ? e.selected : /^(checkbox|radio)$/.test(e.type) && e.checked; };
      case "disabled": return function (e) { return !!e.disabled; };
      case "popover-open": return function (e) { return !!e._pop; };
      case "open": return function (e) { return !!e._pop || is(e, " details dialog ") && e.hasAttribute("open"); };
      case "modal": return function (e) { return !!e._modal && e.hasAttribute("open"); };
      case "enabled": return function (e) { return !e.disabled; };
      case "empty": return function (e) { return !e.childNodes.some(function (c) { return c.nodeType === 1 || c.nodeType === 3 && c._d; }); };
      case "root": return function (e) { return e === document.documentElement; };
      case "scope": return function (e) { return e === (scope.nodeType === 9 ? scope.documentElement : scope); };
      case "defined": return function (e) { return e.localName.indexOf("-") < 0 || !!registry[e.localName]; };
      case "required": case "optional": return function (e) { return is(e, " input select textarea ") && e.hasAttribute("required") === (p === "required"); };
      case "link": case "any-link": return function (e) { return e.localName === "a" && e.hasAttribute("href"); };
      default: if (!NEVER.test(p)) bad(sel); return function () { return false; };
    }
  }
  function matchComplex(parts, e, i) {
    if (!parts[i] || !parts[i].m(e)) return false;
    if (i === 0) return true;
    var c = parts[i].c, n;
    if (c === ">") { n = e.parentNode; return !!(n && n.nodeType === 1 && matchComplex(parts, n, i - 1)); }
    if (c === "+") { n = e.previousElementSibling; return !!(n && matchComplex(parts, n, i - 1)); }
    if (c === "~") { n = e.previousElementSibling; while (n) { if (matchComplex(parts, n, i - 1)) return true; n = n.previousElementSibling; } return false; }
    n = e.parentNode;
    while (n && n.nodeType === 1) { if (matchComplex(parts, n, i - 1)) return true; n = n.parentNode; }
    return false;
  }

  // ---------------- build / serialize ----------------
  // (the host makes the nodes, from what is in KIT: see nodes.rs)
  var KIT;
  function within(e) { return e instanceof SVGElement && e.localName !== "foreignobject" ? 3 : 1; }
  function build(html, piece) { var out = []; ids = __parse(String(html), piece, KIT, ids, out); return out; }
  function loose(ns) { var f = new DocumentFragment(); f.childNodes = ns.slice(); return f; }
  function lively(ns) { ns.forEach(function (n) { if (n.nodeType === 1) { if (n.localName === "script") n._started = false; lively(n.childNodes); } }); return ns; }
  function ser(n) {
    if (n.nodeType === 3) return n.parentNode && RAW.test(n.parentNode.localName) ? n._d : esc(n._d);
    if (n.nodeType === 8) return "<!--" + n._d + "-->";
    if (n.nodeType === 11) return n.childNodes.map(ser).join("");
    var s = "<" + n.localName;
    n._a.forEach(function (a) { s += " " + a[0] + '="' + esc(a[1], true) + '"'; });
    s += ">";
    if (VOID.test(n.localName)) return s;
    return s + (n.localName === "template" ? n.content : n).childNodes.map(ser).join("") + "</" + n.localName + ">";
  }

  // ---------------- document ----------------
  class Document extends Node {
    constructor() { super(9); this.readyState = "loading"; this.currentScript = null; }
    get activeElement() { var f = this._focus; return f && f.isConnected ? f : this.body; } hasFocus() { return true; }
    get documentElement() { return elems(this)[0] || null; }
    get head() { var h = this.documentElement; return h && elems(h).find(named("head")) || null; }
    get body() { var h = this.documentElement; return h && elems(h).find(function (e) { return e.localName === "body" || e.localName === "frameset"; }) || null; } set body(v) { var b = this.body; if (b && v !== b) b.parentNode.replaceChild(v, b); }
    set domain(v) {}
    get title() { var t = this.querySelector("title"); return t ? t.textContent : ""; }
    set title(v) { var t = this.querySelector("title"); if (!t) { t = this.createElement("title"); if (this.head) put(this.head, t, null); } t.textContent = v; }
    get location() { return location; } set location(v) { location.href = v; }
    get URL() { return location.href; } get documentURI() { return location.href; }
    get domain() { return location.hostname; } get referrer() { return ""; }
    get cookie() { return __cookie(null); } set cookie(v) { __cookie(String(v)); }
    get defaultView() { return G; }
    get forms() { return byName(find(this, [["form"]], 0)); }
    get images() { return byName(find(this, [["img"]], 0)); }
    get links() { return this.querySelectorAll("a[href],area[href]"); }
    get scripts() { return find(this, [["script"]], 0); }
    get hidden() { return false; } get visibilityState() { return "visible"; }
    get characterSet() { return "UTF-8"; } get compatMode() { return "CSS1Compat"; } get contentType() { return "text/html"; }
    get fonts() { return { ready: Promise.resolve(), add: function () {}, load: function () { return Promise.resolve([]); }, check: function () { return true; } }; }
    getElementById(id) { return byId(this, String(id)); }
    createElement(t) {
      t = String(t).toLowerCase();
      var d = registry[t];
      if (d) { creating = t; try { var c = new d.ctor(); c._up = true; return c; } catch (x) { errors.push(errText(x)); } finally { creating = null; } }
      return make(t);
    }
    createElementNS(ns, t) { var k = String(t).toLowerCase(), e = ns === SVG ? make(k, DRAWN[k] || SVGElement.prototype) : this.createElement(t); if (ns) e._ns = ns; return e; }
    createTextNode(d) { return text(d); }
    createComment(d) { return comment(d); }
    createDocumentFragment() { return new DocumentFragment(); }
    createEvent(k) { k = String(k).replace(/Events?$|^HTML/gi, ""); for (var n in EVENTS) if (n.toLowerCase() === k.toLowerCase()) return new EVENTS[n](""); throw new DOMException("No such kind of event.", "NotSupportedError"); }
    createRange() { return new Range(); }
    createAttribute(n) { return attribute(String(n).toLowerCase(), "", null); }
    createTreeWalker(root, show, filter) {
      show = show === undefined ? -1 : show;
      var test = function (n) { return !(show & (1 << (n.nodeType - 1))) ? 3 : !filter ? 1 : (filter.acceptNode || filter).call(filter, n); };
      var walker = { root: root, currentNode: root, filter: filter || null, whatToShow: show, nextNode: function () {
        var n = this.currentNode, r = 1;
        for (;;) {
          if (r !== 2 && n.childNodes.length) n = n.childNodes[0];
          else { while (n !== root && n && !n.nextSibling) n = n.parentNode; if (!n || n === root) return null; n = n.nextSibling; }
          if ((r = test(n)) === 1) return (this.currentNode = n);
        }
      }, parentNode: function () {
        for (var n = this.currentNode; n && n !== root;) { n = n.parentNode; if (n && test(n) === 1) return (this.currentNode = n); }
        return null;
      }, previousNode: function () {
        for (var n = this.currentNode, r; n !== root;) {
          if (!n.previousSibling) { n = n.parentNode; if (!n) return null; r = test(n); }
          else for (n = n.previousSibling; (r = test(n)) !== 2 && n.childNodes.length;) n = n.lastChild;
          if (r === 1) return (this.currentNode = n);
        }
        return null;
      }, lastChild: function () {
        for (var n = this.currentNode.lastChild; n; n = n.previousSibling) if (test(n) === 1) return (this.currentNode = n);
        return null;
      }, previousSibling: function () {
        for (var n = this.currentNode === root ? null : this.currentNode.previousSibling; n; n = n.previousSibling) if (test(n) === 1) return (this.currentNode = n);
        return null;
      }, firstChild: function () {
        for (var n = this.currentNode.childNodes[0]; n; n = n.nextSibling) if (test(n) === 1) return (this.currentNode = n);
        return null;
      }, nextSibling: function () {
        for (var n = this.currentNode === root ? null : this.currentNode.nextSibling; n; n = n.nextSibling) if (test(n) === 1) return (this.currentNode = n);
        return null;
      } };
      walker._test = test;
      return walker;
    }
    createNodeIterator(root, show, filter) {
      // (it stands before or behind a node, not on it)
      var w = this.createTreeWalker(root, show, filter), before = true;
      function go(on, way) { return function () { if (before === on) { before = !on; if (w._test(w.currentNode) === 1) return w.currentNode; } return way.call(w); }; }
      w.nextNode = go(true, w.nextNode); w.previousNode = go(false, w.previousNode); w.detach = noop;
      return w;
    }
    get styleSheets() { return list(this.querySelectorAll("style,link[rel=stylesheet]").map(function (e) { return e.sheet; }).filter(Boolean)); }
    get scrollingElement() { return this.documentElement; }
    get charset() { return "UTF-8"; } get inputEncoding() { return "UTF-8"; } get doctype() { return { name: "html", publicId: "", systemId: "", nodeType: 10 }; }
    get dir() { var h = this.documentElement; return h && h.getAttribute("dir") || ""; } set dir(v) { if (this.documentElement) this.documentElement.setAttribute("dir", v); }
    get designMode() { return "off"; } set designMode(v) {}
    get fullscreenElement() { return null; } get fullscreenEnabled() { return false; } get pictureInPictureEnabled() { return false; }
    get embeds() { return []; } get plugins() { return []; } get anchors() { return []; }
    elementsFromPoint() { return []; } caretRangeFromPoint() { return null; }
    exitFullscreen() { return Promise.resolve(); }
    queryCommandSupported() { return false; } queryCommandEnabled() { return false; } queryCommandState() { return false; } queryCommandValue() { return ""; }
    hasStorageAccess() { return Promise.resolve(true); }
    elementFromPoint() { return null; } getAnimations() { return []; }
    importNode(n, d) { return born(copy(n, d)); }
    adoptNode(n) { if (n.parentNode) take(n.parentNode, n); return n; }
    hasFocus() { return true; }
    evaluate() { return { snapshotLength: 0, snapshotItem: function () { return null; }, iterateNext: function () { return null; }, singleNodeValue: null }; }
    getSelection() { return this._sel || (this._sel = selection()); }
    execCommand() { return false; }
    write() { written(unwritten + Array.prototype.join.call(arguments, ""), !this.currentScript); }
    writeln() { this.write(Array.prototype.join.call(arguments, "") + "\n"); }
    open() { return this; } close() { written(unwritten, true); }
    get implementation() { return { createHTMLDocument: newDocument, createDocument: function () { return newDocument(); }, hasFeature: function () { return true; } }; }
  }
  mix(Document, Parent);
  var document = new Document();

  // a separate empty document: libraries (jQuery first of all) write test markup into it
  function newDocument(title) {
    var d = new Document(), h = make("html"), hd = make("head"), b = make("body");
    h.appendChild(hd); h.appendChild(b); h.parentNode = d; d.childNodes = [h]; d._e = null; d.readyState = "complete";
    if (typeof title === "string") { var t = make("title"); t.textContent = title; hd.appendChild(t); }
    own(d, "location", { href: "about:blank", origin: "null", assign: noop, replace: noop, reload: noop, toString: function () { return "about:blank"; } });
    return d;
  }

  // what a script writes lands right behind it, one piece after the other; a piece with something open in
  // it ("<table>") waits for the rest, or for the end of the script
  var unwritten = "";
  function written(h, all) {
    var open = 0, s = document.currentScript;
    unwritten = h;
    h.replace(/<(\/?)([a-z][\w-]*)/gi, function (m, end, t) { open += end ? -1 : VOID.test(t.toLowerCase()) ? 0 : 1; });
    if (!h || open > 0 && !all) return;
    unwritten = "";
    var ns = lively(build(h, 1)), at = s && s.parentNode ? s : null, p = at ? at.parentNode : document.body || document.documentElement;
    if (at && at._end && at._end.parentNode === p) at = at._end;
    var ref = at ? at.nextSibling : null;
    ns.forEach(function (n) { if (s) s._end = n; put(p, n, ref); });
  }

  // ---------------- what happens when elements join the page ----------------
  // what there is to do for which tag; elements a page defines are added as they come
  var JOINS = Object.create(null); JOINS.script = runScript; JOINS.link = linkLoad; JOINS.slot = function (s) { var r = s.getRootNode(); if (r.host && s.assignedNodes().length) refill(r, raw(s, "name") || ""); };
  var JOINRULE = [[JOINS]];
  function joined(n) {
    if (!UNSEEN[n.localName]) shown++;
    if (n.nodeType !== 1) return;
    var k = n.childNodes.length ? find(n, JOINRULE, 0) : NONE, j = JOINS[n.localName];
    if (j) j(n);
    for (var i = 0; i < k.length; i++) JOINS[k[i].localName](k[i]);
    // what is in a shadow root comes to life once its element is on the page
    if (LATER.length) { k = LATER; LATER = []; k.forEach(function (f) { if (f.isConnected) f.childNodes.slice().forEach(joined); else LATER.push(f); }); }
  }
  // a script added by a script: inline code runs now, a file is queued for the host to fetch
  function runScript(s) {
    if (s._started || s.hasAttribute("nomodule")) return;
    var type = (s.getAttribute("type") || "").toLowerCase(), src = s.getAttribute("src"), module = type === "module";
    if (type && !module && !/javascript|ecmascript/.test(type)) return;
    var external = !!src, code = external ? null : s.textContent;
    if (external && /^(data|blob):/i.test(src)) { code = held(src); src = null; }
    if (!src && !code) return;
    s._started = true;
    if (external || module) { byInjected[s._id] = s; injected.push([s._id, src, code, module]); return; }
    var prev = document.currentScript; document.currentScript = s;
    try { (0, eval)(code); } catch (x) { errors.push(errText(x)); }
    written(unwritten, true); document.currentScript = prev;
  }
  // pages wait for a stylesheet or preload to "load" before they draw; there is nothing to wait for here
  function linkLoad(l) {
    if (l._loaded || !l.getAttribute("href") || !/stylesheet|preload|prefetch/.test(l.getAttribute("rel") || "")) return;
    l._loaded = true;
    addTimer(function () { send(l, "load"); }, 1, [], false);
  }
  function callback(e, name, args) { if (typeof e[name] === "function") try { e[name].apply(e, args || []); } catch (x) { errors.push(errText(x)); } }
  function attrChanged(e, k, old, v) { var d = registry[e.localName]; if (d && d.observed.indexOf(k) >= 0) callback(e, "attributeChangedCallback", [k, old, v, null]); }
  function upgrade(e) {
    var d = registry[e.localName];
    if (!e._up) {
      e._up = true;
      Object.setPrototypeOf(e, d.ctor.prototype);
      upgrading = e;
      try { new d.ctor(); } catch (x) { errors.push(errText(x)); }
      upgrading = null;
      e._a.slice().forEach(function (a) { attrChanged(e, a[0], null, a[1]); });
    }
    if (e.isConnected) callback(e, "connectedCallback");
    if (e._left) { e._left = false; e._sr.childNodes.slice().forEach(joined); }
  }
  // is it in a template (its content has place -1), in a copy of that or in another document? The page's own
  // elements in there don't live before they are on the page, all others do right away
  function inert(n) { while (n.parentNode) n = n.parentNode; return n._i === -1 || n.nodeType === 9 && n !== document; }
  function born(n) {
    if (owned) { if (registry[n.localName]) upgrade(n); find(n, [[registry]], 0).forEach(upgrade); }
    return n;
  }
  function bear(p, ns) { if (owned && !p.isConnected && !inert(p)) ns.forEach(born); }
  var customElements = {
    define: function (name, ctor) {
      name = String(name).toLowerCase();
      if (registry[name]) return;
      registry[name] = { ctor: ctor, observed: [].concat(ctor.observedAttributes || []) }; JOINS[name] = upgrade; owned = true;
      [document].concat(ROOTS).forEach(function (r) { if (r.isConnected) find(r, [[name]], 0).forEach(upgrade); });
      if (defined[name]) defined[name].r(ctor);
    },
    get: function (n) { return registry[n] && registry[n].ctor; },
    getName: function (c) { for (var k in registry) if (registry[k].ctor === c) return k; return null; },
    whenDefined: function (n) {
      if (registry[n]) return Promise.resolve(registry[n].ctor);
      if (!defined[n]) { var r, p = new Promise(function (res) { r = res; }); defined[n] = { p: p, r: r }; }
      return defined[n].p;
    },
    upgrade: born,
  };

  // ---------------- telling a page what changed ----------------
  var watchers = [], telling = false;
  function Change(type, target) { this.type = type; this.target = target; }
  Change.prototype = { constructor: Change, addedNodes: list([]), removedNodes: list([]), previousSibling: null, nextSibling: null, attributeName: null, attributeNamespace: null, oldValue: null };
  function tell(type, target, added, removed, before, after, name, old) {
    for (var r = null, i = 0; i < watchers.length; i++) for (var w = watchers[i], j = 0; j < w._on.length; j++) {
      var n = w._on[j][0], o = w._on[j][1];
      if (type === "childList" ? !o.childList : type === "characterData" ? !o.characterData : !(o.attributes || o.attributes === undefined && (o.attributeFilter || o.attributeOldValue)) || o.attributeFilter && o.attributeFilter.indexOf(name) < 0) continue;
      if (n !== target && !(o.subtree && __up(target, n) === n)) continue;
      if (!r) {
        r = new Change(type, target);
        if (added) r.addedNodes = list(added);
        if (removed) r.removedNodes = list(removed);
        if (before) r.previousSibling = before;
        if (after) r.nextSibling = after;
        if (name) r.attributeName = name;
        if (old !== undefined && o[type === "attributes" ? "attributeOldValue" : "characterDataOldValue"]) r.oldValue = old;
      }
      w._q.push(r);
      if (!telling) { telling = true; Promise.resolve().then(hearAll); }
      break;
    }
  }
  function hearAll() { telling = false; watchers.slice().forEach(function (w) { var q = w.takeRecords(); if (q.length) call(function () { w._f.call(w, q, w); }, w); }); }
  class MutationObserver {
    constructor(f) { this._f = f; this._on = []; this._q = []; }
    observe(n, o) { if (!n || !n.nodeType) throw new TypeError("not a node"); this._on = this._on.filter(function (x) { return x[0] !== n; }); this._on.push([n, o || {}]); if (watchers.indexOf(this) < 0) watchers.push(this); }
    disconnect() { var w = this; w._on = []; w._q = []; watchers = watchers.filter(function (x) { return x !== w; }); }
    takeRecords() { var q = this._q; this._q = []; return q; }
  }

  // ---------------- streams (frameworks hydrate from them) ----------------
  class ReadableStream {
    constructor(src) {
      var s = this;
      this._src = src || {}; this._q = []; this._wait = []; this._done = false; this._err = null; this.locked = false;
      this._ctl = { enqueue: function (c) { s._q.push(c); s._flush(); }, close: function () { s._done = true; s._flush(); }, error: function (e) { s._err = e || new Error("stream failed"); s._flush(); }, desiredSize: 1 };
      if (this._src.start) try { this._src.start(this._ctl); } catch (e) { this._ctl.error(e); }
    }
    _flush() {
      while (this._wait.length && (this._q.length || this._done || this._err)) {
        var w = this._wait.shift();
        if (this._q.length) w[0]({ value: this._q.shift(), done: false }); else if (this._err) w[1](this._err); else w[0]({ value: undefined, done: true });
      }
    }
    _read() {
      var s = this;
      return new Promise(function (res, rej) {
        s._wait.push([res, rej]); s._flush();
        if (s._wait.length && s._src.pull && !s._pulling) {
          s._pulling = true;
          Promise.resolve(s._src.pull(s._ctl)).then(function () { s._pulling = false; s._flush(); }, s._ctl.error);
        }
      });
    }
    getReader() { var s = this; s.locked = true; return { read: function () { return s._read(); }, releaseLock: function () { s.locked = false; }, cancel: function () { return s.cancel(); }, closed: Promise.resolve() }; }
    cancel() { this._done = true; this._q = []; this._flush(); return Promise.resolve(); }
    _each(f) { var r = this.getReader(); return (function next() { return r.read().then(function (x) { if (!x.done) return Promise.resolve(f(x.value)).then(next); }); })(); }
    pipeTo(d) { var w = d.getWriter(); return this._each(function (v) { return w.write(v); }).then(function () { return w.close(); }); }
    pipeThrough(t) { this.pipeTo(t.writable); return t.readable; }
    tee() {
      var a = new ReadableStream(), b = new ReadableStream();
      this._each(function (v) { a._ctl.enqueue(v); b._ctl.enqueue(v); }).then(function () { a._ctl.close(); b._ctl.close(); }, function (e) { a._ctl.error(e); b._ctl.error(e); });
      return [a, b];
    }
    [Symbol.asyncIterator]() { var r = this.getReader(); return { next: function () { return r.read(); }, return: function () { return Promise.resolve({ done: true }); }, [Symbol.asyncIterator]: function () { return this; } }; }
  }
  class WritableStream {
    constructor(sink) { this._s = sink || {}; this._p = Promise.resolve(); if (this._s.start) this._s.start({ error: function () {} }); }
    getWriter() {
      var w = this, s = this._s;
      return { write: function (c) { return (w._p = w._p.then(function () { return s.write && s.write(c, {}); })); }, close: function () { return (w._p = w._p.then(function () { return s.close && s.close(); })); }, abort: function (e) { return Promise.resolve(s.abort && s.abort(e)); }, releaseLock: function () {}, ready: Promise.resolve(), closed: Promise.resolve() };
    }
  }
  class TransformStream {
    constructor(t) {
      t = t || {};
      var out = (this.readable = new ReadableStream());
      var c = { enqueue: function (x) { out._ctl.enqueue(x); }, terminate: function () { out._ctl.close(); }, error: function (e) { out._ctl.error(e); } };
      if (t.start) t.start(c);
      this.writable = new WritableStream({ write: function (x) { return t.transform ? t.transform(x, c) : c.enqueue(x); }, close: function () { return Promise.resolve(t.flush && t.flush(c)).then(c.terminate); } });
    }
  }
  // (the host does the work: pages stream megabytes of text through these)
  function TextEncoder() {}
  TextEncoder.prototype.encode = function (s) { return __enc(s === undefined ? "" : String(s).toWellFormed()); };
  TextEncoder.prototype.encodeInto = function (s, to) { var b = this.encode(s).subarray(0, to.length); to.set(b); return { read: s.length, written: b.length }; };
  function TextDecoder() { this._rest = null; }
  TextDecoder.prototype.decode = function (a, o) {
    var b = a ? (ArrayBuffer.isView(a) ? new Uint8Array(a.buffer, a.byteOffset, a.byteLength) : new Uint8Array(a)) : new Uint8Array(0), r = this._rest;
    // the start of a letter that was cut off at the end of the last piece
    if (r) { var j = new Uint8Array(r.length + b.length); j.set(r); j.set(b, r.length); b = j; }
    var n = o && o.stream ? __cut(b) : b.length;
    this._rest = n < b.length ? b.slice(n) : null;
    return __dec(n < b.length ? b.subarray(0, n) : b);
  };

  // ---------------- Intl: dates, numbers and sorting as Chrome does them in English ----------------
  // (pages compare what their server wrote with what they would write themselves, and start all over if it differs)
  var MONTHS = "January February March April May June July August September October November December".split(" ");
  var DAYS = "Sunday Monday Tuesday Wednesday Thursday Friday Saturday".split(" ");
  // hours from UTC, when summer time begins and ends (see RULES), and a name where Chrome has one
  var ZONES = "UTC 0|America/New_York -5U Eastern|America/Chicago -6U Central|America/Denver -7U Mountain|America/Los_Angeles -8U Pacific|America/Phoenix -7 Mountain|America/Anchorage -9U AKlaska|Pacific/Honolulu -10 Hawaii-Aleutian|America/Halifax -4U Atlantic|America/Toronto -5U Eastern|America/Vancouver -8U Pacific|America/Detroit -5U Eastern|America/Edmonton -7U Mountain|America/Winnipeg -6U Central|America/Puerto_Rico -4 Atlantic|America/St_Johns -3.5U|America/Sao_Paulo -3|America/Argentina/Buenos_Aires -3|America/Bogota -5|America/Lima -5|America/Mexico_City -6 Central|America/Caracas -4|Europe/London 0E|Europe/Dublin 0E|Europe/Lisbon 0E|Europe/Paris 1E|Europe/Berlin 1E|Europe/Madrid 1E|Europe/Rome 1E|Europe/Amsterdam 1E|Europe/Brussels 1E|Europe/Vienna 1E|Europe/Zurich 1E|Europe/Stockholm 1E|Europe/Oslo 1E|Europe/Copenhagen 1E|Europe/Prague 1E|Europe/Warsaw 1E|Europe/Budapest 1E|Europe/Athens 2E|Europe/Helsinki 2E|Europe/Kiev 2E|Europe/Kyiv 2E|Europe/Bucharest 2E|Europe/Sofia 2E|Europe/Istanbul 3|Europe/Moscow 3|Africa/Lagos 1|Africa/Cairo 2F|Africa/Johannesburg 2|Africa/Nairobi 3|Asia/Jerusalem 2J|Asia/Riyadh 3|Asia/Tehran 3.5|Asia/Dubai 4|Asia/Karachi 5|Asia/Kolkata 5.5|Asia/Calcutta 5.5|Asia/Colombo 5.5|Asia/Kathmandu 5.75|Asia/Dhaka 6|Asia/Bangkok 7|Asia/Jakarta 7|Asia/Ho_Chi_Minh 7|Asia/Shanghai 8|Asia/Hong_Kong 8|Asia/Singapore 8|Asia/Taipei 8|Asia/Manila 8|Asia/Kuala_Lumpur 8|Australia/Perth 8|Asia/Seoul 9|Asia/Tokyo 9|Australia/Sydney 10A|Australia/Melbourne 10A|Australia/Brisbane 10|Australia/Adelaide 9.5A|Pacific/Auckland 12N|GMT 0|Etc/UTC 0|Etc/GMT 0|US/Eastern -5U Eastern|US/Central -6U Central|US/Mountain -7U Mountain|US/Pacific -8U Pacific";
  // month, which one in it (0: the last), day of the week, hour in winter time; twice, for begin and end (E: the hour is in UTC)
  var RULES = { U: [2, 2, 0, 2, 10, 1, 0, 1], E: [2, 0, 0, 1, 9, 0, 0, 1], A: [9, 1, 0, 2, 3, 1, 0, 2], N: [8, 0, 0, 2, 3, 1, 0, 2], F: [3, 0, 5, 0, 9, 0, 4, 23], J: [2, 0, 5, 2, 9, 0, 0, 1] };
  function zone(name) {
    var m = name === undefined ? zone.here || (zone.here = ZONES.split("|").map(function (z) { return zone(z.split(" ")[0]); }).find(function (z) {
      return [0, 6].every(function (k) { var t = Date.UTC(new Date().getFullYear(), k, 9); return z.off(t) === -new Date(t).getTimezoneOffset(); });
    }) || { name: "UTC", off: function (t) { return -new Date(t).getTimezoneOffset(); } }) : zone[name = String(name).toLowerCase()];
    if (m) return m;
    m = ZONES.split("|").find(function (z) { return z.split(" ")[0].toLowerCase() === name; });
    var o = m ? /^(\S+) ([-\d.]+)(\w?) ?(.*)$/.exec(m) : /^(([+-]\d\d):?(\d\d))()$/.exec(name), r = m && RULES[o[3]];
    if (!o) throw new RangeError("Invalid time zone specified: " + name);
    var h = m ? +o[2] : +o[2] + (o[2] < 0 ? -o[3] : +o[3]) / 60;
    return zone[name] = { name: h || r ? o[1] : "UTC", long: m && o[4], off: function (t, summer) {
      var y = new Date(t).getUTCFullYear(), at = r && [0, 4].map(function (k) {
        var n = r[k + 1], d = new Date(Date.UTC(y, r[k] + !n, n && 1)), w = n ? (r[k + 2] - d.getUTCDay() + 7) % 7 + n * 7 - 7 : -(d.getUTCDay() - r[k + 2] + 7) % 7;
        return +d + (w * 24 + r[k + 3] - (r === RULES.E ? 0 : h)) * 36e5;
      });
      var on = !!r && (at[0] < at[1] ? t >= at[0] && t < at[1] : t >= at[0] || t < at[1]);
      return summer ? on : h * 60 + on * 60;
    } };
  }
  function zoneName(z, t, how, land) {
    var o = z.off(t), a = Math.abs(o), m = a % 60, long = /^long/.test(how), n = (long || /^(US|CA)$/.test(land)) && z.long, dst = n && z.off(t, true);
    if (!/Offset/.test(how)) {
      if (z.name === "UTC") return long ? "Coordinated Universal Time" : "UTC";
      if (n) { var s = /Generic/.test(how) ? "" : dst ? "D" : "S"; return long ? n.replace("AK", "Ak") + (s ? dst ? " Daylight" : " Standard" : "") + " Time" : /^[A-Z]+/.exec(n)[0] + s + "T"; }
    }
    return "GMT" + (o || long ? (o < 0 ? "-" : "+") + (long && a < 600 ? "0" : "") + (a - m) / 60 + (m || long ? ":" + (m < 10 ? "0" : "") + m : "") : "");
  }
  // a language tag as [language, country, whole]
  function lang(l) { l = String(Array.isArray(l) ? l[0] || "en-US" : l || "en-US"); var p = l.split("-"), c = p.slice(1).find(function (x) { return /^[a-z]{2}$/i.test(x); }); return [p[0].toLowerCase(), (c || (p[0] === "en" ? "US" : "")).toUpperCase(), l]; }
  // what a date is to be shown with: `need` and `all` are what to take if nothing of it is asked for
  function dateOpts(o, need, all) {
    o = Object.assign({}, o);
    var has = function (w) { return w.split(" ").some(function (k) { return o[k] !== undefined; }); }, d = "weekday year month day", t = "dayPeriod hour minute second fractionalSecondDigits";
    if (!has("dateStyle timeStyle") && !has(need === "date" ? d : need === "time" ? t : d + " " + t)) {
      if (all !== "time") o.year = o.month = o.day = "numeric";
      if (all !== "date") o.hour = o.minute = o.second = "numeric";
    }
    return o;
  }
  function dateParts(v, o, l) {
    v = v === undefined ? Date.now() : +v;
    if (isNaN(v)) throw new RangeError("Invalid time value");
    var z = zone(o.timeZone), d = new Date(v + z.off(v) * 6e4), out = [], ds = o.dateStyle, ts = o.timeStyle;
    var wd = o.weekday, y = o.year, m = o.month, day = o.day, h = o.hour, mi = o.minute, s = o.second, zn = o.timeZoneName, fr = o.fractionalSecondDigits;
    if (ds) { y = ds === "short" ? "2-digit" : "numeric"; day = "numeric"; m = ds === "short" ? day : ds === "medium" ? "short" : "long"; wd = ds === "full" && "long"; }
    if (ts) { h = "numeric"; mi = "2-digit"; s = ts !== "short" && mi; zn = ts === "full" ? "long" : ts === "long" && "short"; }
    var at = l[1], us = at === "US", en = l[0] === "en", iso = /^(sv|lt|en-CA|fr-CA)/.test(l[2]), first = us || iso, text = m && m.length !== 7;
    var h12 = o.hour12 !== undefined ? o.hour12 : o.hourCycle ? /h1/.test(o.hourCycle) : en && at !== "GB" && at !== "IE";
    function put(type, v) { var p = out[out.length - 1]; if (type === "literal" && p && p.type === type) p.value += v; else out.push({ type: type, value: String(v) }); }
    function two(n, pad) { return (pad && n < 10 ? "0" : "") + n; }
    function name(list, n, how) { return how === "long" ? list[n] : list[n].slice(0, how === "narrow" ? 1 : 3); }
    var D = d.getUTCDate(), M = d.getUTCMonth(), Y = d.getUTCFullYear(), H = d.getUTCHours();
    if (y === "2-digit") Y = two(Y % 100, true);
    if (wd) {
      if (us && day && !m) { put("day", D); put("literal", " "); }
      put("weekday", name(DAYS, d.getUTCDay(), wd));
      if (m) put("literal", at === "GB" ? text && !(y && wd === "long") ? " " : ", " : at === "AU" && text && !ds && wd === "long" ? " " : ", ");
      else if (day && !us) put("literal", " ");
    }
    var pad = { GB: 1, AU: 1, NZ: 1, FR: 1, BR: 1, RU: 1, TR: 1 }[at] && y && day && !(ds && at === "AU"), f = [];
    if (text) {
      var mon = ["month", name(MONTHS, M, m)]; D = ["day", two(D, day === "2-digit")];
      if (!day) f = y ? [mon, " ", ["year", Y]] : [mon];
      else if (us || iso && en) f = [mon, " ", D].concat(y ? [", ", ["year", Y]] : []);
      else f = [D, " ", mon].concat(y ? [" ", ["year", Y]] : []);
    } else {
      if (ds === "short" && !us && !/IN|AU/.test(at)) Y = d.getUTCFullYear();
      pad = pad || iso && y || ds && at === "IN" || !us && !y && m && day && en && at !== "AU";
      D = ["day", two(D, day === "2-digit" || pad)];
      M = ["month", two(M + 1, m === "2-digit" || pad)];
      f = [m && M, (m || !wd || !us) && day && D]; if (!first) f.reverse();
      if (y) { if (iso && m) f.unshift(["year", Y]); else f.push(["year", Y]); }
      var sep = iso ? "-" : /^(de|ru|pl|tr|cs|fi|nb|da|uk)$/.test(l[0]) ? "." : "/";
      f = f.filter(Boolean).reduce(function (a, x) { return a.concat(a.length ? [sep, x] : [x]); }, []);
    }
    f.forEach(function (x) { if (x.length === 2 && x.map) put(x[0], x[1]); else put("literal", x); });
    var time = h || mi || s || fr;
    if (out.length && (time || zn)) put("literal", m === "long" && en && time ? " at " : wd && !m && !y && !day || l[0] === "sv" ? " " : ", ");
    if (h) put("hour", two(h12 ? H % 12 || 12 : H, h === "2-digit" || !h12 && (us || ts || !en || s && mi === "numeric" || zn || !mi || wd && !m)));
    if (mi) { if (h) put("literal", ":"); put("minute", two(d.getUTCMinutes(), h || s)); }
    if (s) { if (mi) put("literal", ":"); put("second", two(d.getUTCSeconds(), mi || s === "2-digit")); }
    if (fr) { if (s) put("literal", "."); put("fractionalSecond", two(d.getUTCMilliseconds()).padStart(3, "0").slice(0, fr)); }
    if (h && h12) { put("literal", " "); var ap = H < 12 ? "AM" : "PM"; put("dayPeriod", us ? ap : at === "CA" ? (H < 12 ? "a.m." : "p.m.") : ap.toLowerCase()); }
    if (zn) { if (time) put("literal", " "); put("timeZoneName", zoneName(z, v, zn, l[1])); }
    return out;
  }
  function joinParts(p) { return p.map(function (x) { return x.value; }).join(""); }
  // a number's digits and the place of its point, with halves rounded up
  function digits(n, max, sig) {
    var m = /^(\d+)\.?(\d*)(?:e([+-]\d+))?$/.exec(String(n)), w = m[1] + m[2], at = m[1].length + (+m[3] || 0), z = /^0*/.exec(w)[0].length;
    w = w.slice(z); at = w ? at - z : 0;
    var keep = sig ? Math.max(sig, max < 0 ? at : 0) : at + max;
    if (w.length > keep) {
      var up = keep >= 0 && w.charAt(keep) >= "5"; w = keep > 0 ? w.slice(0, keep) : "";
      if (up) w = w.replace(/([0-8]?)(9*)$/, function (_, a, b) { if (!a) at++; return +a + 1 + b.replace(/9/g, "0"); });
      w = w.replace(/0+$/, ""); if (!w) at = 0;
    }
    while (w.length < at) w += "0";
    while (at < 0) { w = "0" + w; at++; }
    return [w.slice(0, at) || "0", w.slice(at)];
  }
  var MONEY = { USD: "$", EUR: "\u20ac", GBP: "\u00a3", INR: "\u20b9", JPY: "\u00a5", CNY: "CN\u00a5", KRW: "\u20a9", CAD: "CA$", AUD: "A$", NZD: "NZ$", MXN: "MX$", BRL: "R$", HKD: "HK$", TWD: "NT$", ILS: "\u20aa", VND: "\u20ab", PHP: "\u20b1" };
  var UNITS = { kilometer: " km", meter: " m", centimeter: " cm", millimeter: " mm", mile: " mi", foot: " ft", inch: " in", kilogram: " kg", gram: " g", pound: " lb", ounce: " oz", liter: " L", celsius: "\u00b0C", fahrenheit: "\u00b0F", percent: "%", second: " sec", millisecond: " ms", minute: " min", hour: " hr", kilobyte: " kB", megabyte: " MB", gigabyte: " GB", terabyte: " TB", "kilometer-per-hour": " km/h", "mile-per-hour": " mph" };
  function numOpts(o) {
    o = Object.assign({}, o);
    var money = o.style === "currency", none = /^(JPY|KRW|VND|CLP|ISK)$/i.test(o.currency), short = o.notation === "compact", min = o.minimumFractionDigits, max = o.maximumFractionDigits;
    var d = money && !short ? none ? 0 : 2 : 0;
    if (min === undefined) min = max === undefined ? d : Math.min(d, max);
    if (max === undefined) max = short && o.minimumFractionDigits === undefined ? -1 : Math.max(min, money ? d : o.style === "percent" ? 0 : 3);
    o.minimumFractionDigits = +min; o.maximumFractionDigits = +max;
    return o;
  }
  function numParts(v, o, l) {
    var out = [], big = typeof v === "bigint", n = big ? v : Number(v), neg = n < 0 || Object.is(n, -0), en = l[0] === "en", sign = o.signDisplay, w, i = 0;
    function put(type, v) { out.push({ type: type, value: v }); }
    if (neg) n = -n;
    if (o.style === "percent") n *= 100;
    var at = l[1], odd = !big && !isFinite(n), cut = function (x) { return digits(x, o.maximumFractionDigits, o.maximumFractionDigits < 0 ? 2 : o.maximumSignificantDigits); };
    if (!odd) {
      if (o.notation === "compact") { while (n >= 1000 && i < 4) { n /= 1000; i++; } if (cut(n)[0] === "1000" && i < 4) { n /= 1000; i++; } }
      w = cut(n);
      while (w[1].length < (o.maximumSignificantDigits ? 0 : o.minimumFractionDigits)) w[1] += "0";
      w[0] = w[0].padStart(o.minimumIntegerDigits || 1, "0");
      if (neg && sign === "negative" && !/[1-9]/.test(w.join(""))) neg = false;
    }
    if (neg && sign !== "never") put("minusSign", l[0] === "sv" ? "\u2212" : "-");
    else if (sign === "always" || sign === "exceptZero" && n) put("plusSign", "+");
    var code = String(o.currency).toUpperCase(), money = MONEY[code] || code, after = !en && !/^(ja|zh|ko|hi|th)$/.test(l[0]);
    if (o.style === "currency") {
      if (o.currencyDisplay === "code") money = code;
      else if (o.currencyDisplay === "narrowSymbol" || code.slice(0, 2) === at) money = money.replace(/^[A-Z]+(?=[^A-Z])/, "");
      else if (at === "AU") money = code;
      else if (en && at !== "US" && (code === "JPY" || code === "USD" && at !== "IN")) money = code.slice(0, 2) + money;
      if (!after) { put("currency", money); if (/[A-Z]$/.test(money) && !odd) put("literal", "\u00a0"); }
    }
    if (odd) { if (n !== n) put("nan", "NaN"); else put("infinity", "\u221e"); }
    else {
      var dot = /^(de|es|it|pt|nl|id|tr|da|el|fr|sv|nb|no|fi|ru|pl|cs|uk|hu)$/.test(l[0]) ? "," : ".", gap = dot === "." ? "," : l[0] === "fr" ? "\u202f" : /^(sv|nb|no|fi|ru|pl|cs|uk|hu)$/.test(l[0]) ? "\u00a0" : ".";
      (o.useGrouping === false ? w[0] : w[0].replace(l[1] === "IN" ? /\B(?=(\d\d)*\d{3}$)/g : /\B(?=(\d{3})+$)/g, " ")).split(" ").forEach(function (g, k) { if (k) put("group", gap); put("integer", g); });
      if (w[1]) { put("decimal", dot); put("fraction", w[1]); }
      if (i) { if (o.compactDisplay === "long") put("literal", " "); put("compact", o.compactDisplay === "long" ? ["thousand", "million", "billion", "trillion"][i - 1] : "KMBT".charAt(i - 1)); }
    }
    if (o.style === "currency" && after) { put("literal", "\u00a0"); put("currency", money); }
    if (o.style === "percent") { if (after) put("literal", "\u00a0"); put("percentSign", "%"); }
    if (o.style === "unit") { var u = o.unitDisplay === "long" ? " " + o.unit + (n === 1 ? "" : "s") : UNITS[o.unit] || " " + o.unit; if (u.charAt(0) === " ") { put("literal", " "); u = u.slice(1); } put("unit", u); }
    return out;
  }
  // words in the order of a dictionary: letters first without their accents and case, then with them
  var keys = new Map();
  function sortKey(s, numbers) {
    var k = keys.get(s);
    if (!k) {
      if (keys.size > 5000) keys.clear();
      var d = s.normalize("NFD").replace(/\u00df/g, "ss"), low = d.toLowerCase();
      k = [low.replace(/[\u0300-\u036f]/g, "").replace(/[^a-z\d]/g, function (c) {
        var i = " _-,;:!?.'\"()[]{}@*/\\&#%\x60^+<=>|~$".indexOf(c);
        return i >= 0 ? String.fromCharCode(i + 1) : c >= "\u3040" && c < "\u3100" ? "\uf000" + String.fromCharCode(c.charCodeAt(0) - (c > "\u30a0" && c < "\u30f7" ? 96 : 0)) : c >= "\u3400" && c < "\ua000" ? "\uf001" + c : c;
      }), low, d];
      keys.set(s, k);
    }
    return numbers ? [k[0].replace(/\d+/g, function (n) { return n.replace(/^0+/, "").padStart(30, "0"); }), k[1], k[2]] : k;
  }
  function collate(a, b, o) {
    a = String(a); b = String(b);
    if (a === b) return 0;
    var how = o && o.sensitivity, x = sortKey(a, o && o.numeric), y = sortKey(b, o && o.numeric), lt = function (i) { return x[i] < y[i] ? -1 : x[i] > y[i] ? 1 : 0; };
    return lt(0) || (how === "base" || how === "case" ? 0 : lt(1)) || (how === "base" || how === "accent" ? 0 : -lt(2));
  }
  function ago(v, u, o) {
    u = String(u).replace(/s$/, ""); v = Number(v);
    var a = Math.abs(v), past = v < 0 || Object.is(v, -0), day = u === "day", short = o.style === "short" || o.style === "narrow";
    var n = o.style === "narrow" ? { month: "mo" }[u] || u.charAt(0) : short ? { second: "sec.", minute: "min.", hour: "hr.", week: "wk.", month: "mo.", year: "yr.", quarter: a === 1 ? "qtr." : "qtrs." }[u] || u : u;
    if (o.numeric === "auto" && a < 2 && v % 1 === 0) {
      var w = day ? ["yesterday", "today", "tomorrow"][v + 1] : u === "second" ? v ? "" : "now" : v && /minute|hour/.test(u) ? "" : ["last ", "this ", "next "][v + 1] + n.replace("qtrs", "qtr");
      if (w) return w;
    }
    w = joinParts(numParts(a, numOpts(), lang())) + (o.style === "narrow" ? "" : " ") + n + (a === 1 || short && (!day || o.style === "narrow") ? "" : "s");
    return past ? w + " ago" : "in " + w;
  }
  function formatter(make, proto) {
    var F = function (l, o) { if (!(this instanceof F)) return new F(l, o); this._l = lang(l); this._o = make ? make(o) : Object.assign({}, o); };
    Object.assign(F.prototype, proto);
    if (!F.prototype.resolvedOptions) F.prototype.resolvedOptions = function () { return Object.assign({ locale: this._l[2], numberingSystem: "latn" }, this._o); };
    // (handed on without its formatter, as in list.map(f.format), it still works)
    ["format", "compare"].forEach(function (k) { var f = proto[k]; if (f) Object.defineProperty(F.prototype, k, { configurable: true, get: function () { var me = this; return function (a, b) { return f.call(me, a, b); }; } }); });
    F.supportedLocalesOf = function (l) { return [].concat(l || []); };
    return F;
  }
  var Intl = {
    DateTimeFormat: formatter(function (o) { o = dateOpts(o, "any", "date"); zone(o.timeZone); return o; }, {
      format: function (d) { return joinParts(dateParts(d, this._o, this._l)); },
      formatToParts: function (d) { return dateParts(d, this._o, this._l); },
      formatRange: function (a, b) { a = this.format(a); b = this.format(b); return a === b ? a : a + " \u2013 " + b; },
      resolvedOptions: function () { return Object.assign({ locale: this._l[2], calendar: "gregory", numberingSystem: "latn", timeZone: "" }, this._o, { timeZone: zone(this._o.timeZone).name }); }
    }),
    NumberFormat: formatter(numOpts, { format: function (n) { return joinParts(numParts(n, this._o, this._l)); }, formatToParts: function (n) { return numParts(n, this._o, this._l); } }),
    Collator: formatter(null, { compare: function (a, b) { return collate(a, b, this._o); } }),
    PluralRules: formatter(null, {
      select: function (n) { n = Math.abs(n); var t = n % 10, h = n % 100; return this._o.type !== "ordinal" ? n === 1 ? "one" : "other" : t === 1 && h !== 11 ? "one" : t === 2 && h !== 12 ? "two" : t === 3 && h !== 13 ? "few" : "other"; },
      resolvedOptions: function () { return { locale: this._l[2], pluralCategories: this._o.type === "ordinal" ? ["few", "one", "two", "other"] : ["one", "other"] }; }
    }),
    RelativeTimeFormat: formatter(null, { format: function (v, u) { return ago(v, u, this._o); }, formatToParts: function (v, u) { return [{ type: "literal", value: ago(v, u, this._o) }]; } }),
    ListFormat: formatter(null, { format: function (l) {
      var o = this._o, unit = o.type === "unit", last = unit ? "" : o.type === "disjunction" ? "or " : o.style && o.style !== "long" ? "& " : "and ", gap = unit && o.style === "narrow" ? " " : ", ";
      l = Array.from(l);
      return l.length < 2 ? l.join("") : l.length < 3 && last ? l.join(" " + last) : l.slice(0, -1).join(gap) + gap + last + l[l.length - 1];
    } }),
    Segmenter: formatter(null, { segment: function (s) {
      var i = 0, words = this._o.granularity === "word"; s = String(s);
      return (words ? s.match(/[\p{L}\p{N}_]+(?:[.'\u2019:][\p{L}\p{N}_]+)*|\s+|[^]/gu) || [] : s.match(/\P{M}[\p{M}\u200d\ufe0f]*/gu) || []).map(function (c) { var r = { segment: c, index: i, input: s }; if (words) r.isWordLike = /[\p{L}\p{N}]/u.test(c); i += c.length; return r; });
    } }),
    DisplayNames: formatter(null, { of: function (c) { return String(c); } }),
    Locale: function (t) { var p = lang(t); this.language = p[0]; this.region = p[1] || undefined; this.baseName = p[2]; this.toString = function () { return p[2]; }; this.maximize = this.minimize = function () { return this; }; },
    getCanonicalLocales: function (l) { return [].concat(l || []); },
    supportedValuesOf: function (k) { return k === "timeZone" ? ZONES.split("|").map(function (z) { return z.split(" ")[0]; }) : []; },
  };
  [["toLocaleString", "any", "all"], ["toLocaleDateString", "date", "date"], ["toLocaleTimeString", "time", "time"]].forEach(function (k) {
    hide(Date.prototype, k[0], function (l, o) { return isNaN(this) ? "Invalid Date" : joinParts(dateParts(+this, dateOpts(o, k[1], k[2]), lang(l))); });
  });
  [Number, BigInt].forEach(function (C) { hide(C.prototype, "toLocaleString", function (l, o) { return joinParts(numParts(this.valueOf(), numOpts(o), lang(l))); }); });
  hide(String.prototype, "localeCompare", function (b, l, o) { return collate(this, b, o); });
  // (small builds leave out the engine's own, see scripts/tune.py)
  if (!Array.fromAsync) hide(Array, "fromAsync", ({ async fromAsync(from, f = undefined, self) {
    var out = new (typeof this === "function" ? this : Array)(), k = 0;
    async function add(x) { out[k] = f ? await f.call(self, x, k) : x; k++; }
    if (from[Symbol.asyncIterator] || from[Symbol.iterator]) for await (var x of from) await add(x);
    else while (k < from.length) await add(await from[k]);
    out.length = k;
    return out;
  } }).fromAsync);

  // ---------------- things pages expect to exist, even if they can do nothing here ----------------
  function later(f) { addTimer(f, 0, [], false); }
  function quiet(extra) { return Object.assign({ addEventListener: function () {}, removeEventListener: function () {}, dispatchEvent: function () { return true; }, postMessage: function () {}, send: function () {}, close: function () {}, terminate: function () {} }, extra); }
  function idbRequest() { var r = Object.assign(Object.create(G.IDBRequest.prototype), { result: null, error: new Error("IndexedDB is not available"), readyState: "done", addEventListener: function (t, f) { this["on" + t] = f; }, removeEventListener: function () {} }); later(function () { if (r.onerror) call(r.onerror, r, { target: r, type: "error", preventDefault: function () {} }); }); return r; }
  class MessagePort extends EventTarget {
    postMessage(d) { var p = this._to; later(function () { send(p, "message", { data: d }, "Message"); }); }
    start() {} close() {}
  }
  function MessageChannel() { var a = this.port1 = new MessagePort(), b = this.port2 = new MessagePort(); a._to = b; b._to = a; }
  class DOMException extends Error {
    constructor(m, n) { super(m === undefined ? "" : m); this.name = n || "Error"; }
    get code() { return { NotFoundError: 8, NotSupportedError: 9, InvalidStateError: 11, SyntaxError: 12, AbortError: 20, QuotaExceededError: 22, TimeoutError: 23 }[this.name] || 0; }
  }
  // (Maps, dates, what is undefined and what goes round in circles all survive)
  function clone(v, seen) {
    if (typeof v === "function" || typeof v === "symbol") throw new DOMException(String(v) + " could not be cloned.", "DataCloneError");
    if (v === null || typeof v !== "object") return v;
    if (seen.has(v)) return seen.get(v);
    var t = v.constructor, c;
    if (t === Map) { seen.set(v, c = new Map()); v.forEach(function (x, k) { c.set(clone(k, seen), clone(x, seen)); }); return c; }
    if (t === Set) { seen.set(v, c = new Set()); v.forEach(function (x) { c.add(clone(x, seen)); }); return c; }
    if (v instanceof Date || v instanceof RegExp) return new t(v);
    if (v instanceof ArrayBuffer || ArrayBuffer.isView(v)) return v.slice ? v.slice() : v;
    if (v instanceof Error) { c = new Error(v.message); c.name = v.name; c.stack = v.stack; return c; }
    seen.set(v, c = Array.isArray(v) ? [] : {});
    Object.keys(v).forEach(function (k) { c[k] = clone(v[k], seen); });
    return c;
  }

  // ---------------- window ----------------
  var loc = { href: __url }, crumbs = __cookie(null);
  // the parts of an address, or null when it is none
  var urls = new Map();
  function urlOf(s) {
    var u = urls.get(s), p;
    if (u !== undefined) return u;
    if (urls.size > 300) urls.clear();
    p = __urlparts(s).split("\n");
    u = p[6] ? { protocol: p[0], host: p[2] ? p[1] + ":" + p[2] : p[1], hostname: p[1], port: p[2], pathname: p[3], search: p[4], hash: p[5], origin: p[6] } : null;
    urls.set(s, u);
    return u;
  }
  function parts() { return urlOf(loc.href); }
  // A move to another #part of the same address stays on the page: scripts are told, nothing is
  // loaded. That is how hash-routed apps change views.
  function visit(url) {
    var old = loc.href;
    if (url.indexOf("#") < 0 || url.split("#")[0] !== old.split("#")[0]) { navTo = url; return; }
    if (url === old) return;
    loc.href = url;
    later(function () {
      send(G, "popstate", null, "PopState"); send(G, "hashchange", { oldURL: old, newURL: url }, "HashChange");
    });
  }
  var location = {
    get href() { return loc.href; }, set href(v) { visit(__join(loc.href, String(v))); },
    assign: function (v) { visit(__join(loc.href, String(v))); }, replace: function (v) { visit(__join(loc.href, String(v))); },
    // the same page again only makes sense once a script got a cookie, as the "is this a browser" pages do
    reload: function () { if (__cookie(null) !== crumbs) navTo = loc.href; }, toString: function () { return loc.href; },
    get origin() { return parts().origin; },
  };
  // (what is stored sits on the thing itself, as pages also read localStorage.name)
  class Storage {
    getItem(k) { return hasOwn.call(this, k) ? String(this[k]) : null; }
    setItem(k, v) { this[k] = String(v); }
    removeItem(k) { delete this[k]; }
    key(i) { return Object.keys(this)[i] || null; }
    clear() { for (var k in this) delete this[k]; }
    get length() { return Object.keys(this).length; }
  }

  function addTimer(f, ms, args, rep) {
    if (typeof f === "string") { var code = f; f = function () { (0, eval)(code); }; }
    if (typeof f !== "function") return 0;
    // (a timer set by a timer that was set by a timer... waits 4 ms at least, as in browsers: page time goes on
    // for what asks again and again whether something is there yet)
    var id = ++timerSeq, wait = Math.max(depth > 4 ? 4 : 0, +ms || 0);
    timers.push({ id: id, f: f, at: CLOCK + wait, ms: Math.max(4, wait), args: args, rep: rep, depth: depth + 1 });
    return id;
  }
  function clearTimer(id) { timers = timers.filter(function (t) { return t.id !== id; }); }

  class Headers {
    constructor(h) { this.m = {}; var s = this; if (h) { if (Array.isArray(h)) h.forEach(function (p) { s.set(p[0], p[1]); }); else if (h.m) s.m = Object.assign({}, h.m); else Object.keys(h).forEach(function (k) { s.set(k, h[k]); }); } }
    get(k) { k = String(k).toLowerCase(); return k in this.m ? this.m[k] : null; }
    set(k, v) { this.m[String(k).toLowerCase()] = String(v); }
    append(k, v) { this.set(k, v); }
    has(k) { return String(k).toLowerCase() in this.m; }
    delete(k) { delete this.m[String(k).toLowerCase()]; }
    forEach(f) { var m = this.m; Object.keys(m).forEach(function (k) { f(m[k], k); }); }
    entries() { var m = this.m; return Object.keys(m).map(function (k) { return [k, m[k]]; })[Symbol.iterator](); }
    keys() { return Object.keys(this.m)[Symbol.iterator](); }
    values() { var m = this.m; return Object.keys(m).map(function (k) { return m[k]; })[Symbol.iterator](); }
    getSetCookie() { return []; }
    [Symbol.iterator]() { return this.entries(); }
  }
  class Request {
    constructor(u, i) {
      var from = u instanceof Request ? u : null;
      Object.assign(this, from, i);
      this.url = from ? from.url : __join(loc.href, String(u));
      this.method = String(this.method || "GET").toUpperCase();
      this.headers = new Headers(this.headers);
      if (!this.signal) this.signal = new AbortController().signal;
    }
    clone() { return new Request(this); }
  }
  class AbortSignal extends EventTarget {
    constructor() { super(); this.aborted = false; this.reason = undefined; this.onabort = null; }
    throwIfAborted() { if (this.aborted) throw this.reason; }
    static timeout(ms) { var s = new AbortSignal(); addTimer(function () { abort(s, new DOMException("signal timed out", "TimeoutError")); }, ms, [], false); return s; }
    static any(list) { var s = new AbortSignal(); Array.from(list).forEach(function (x) { if (x.aborted) abort(s, x.reason); else x.addEventListener("abort", function () { abort(s, x.reason); }); }); return s; }
    static abort(why) { var s = new AbortSignal(); abort(s, why); return s; }
  }
  function abort(s, why) {
    if (s.aborted) return;
    s.aborted = true; s.reason = why === undefined ? new DOMException("The operation was aborted.", "AbortError") : why;
    send(s, "abort");
  }
  function AbortController() { this.signal = new AbortSignal(); }
  AbortController.prototype.abort = function (why) { abort(this.signal, why); };
  class Response {
    constructor(body, o) { o = o || {}; this._b = body == null ? "" : String(body); this.status = o.status === 0 ? 0 : o.status || 200; this.ok = this.status >= 200 && this.status < 300; this.headers = new Headers(o.headers); this.url = o.url || ""; this.statusText = ""; this.redirected = false; this.type = this.status ? "basic" : "opaque"; }
    get body() { var b = this._b; return this._s || (this._s = new ReadableStream({ start: function (c) { if (b) c.enqueue(new TextEncoder().encode(b)); c.close(); } })); }
    text() { return Promise.resolve(this._b); }
    json() { var b = this._b; return new Promise(function (r, j) { try { r(JSON.parse(b)); } catch (e) { j(e); } }); }
    blob() { return Promise.resolve(new Blob([this._b], { type: this.headers.get("content-type") || "" })); }
    arrayBuffer() { return this.bytes().then(function (b) { return b.buffer; }); }
    bytes() { return Promise.resolve(new TextEncoder().encode(this._b)); }
    clone() { return new Response(this._b, { status: this.status, headers: this.headers }); }
  }
  // A request as the host takes it: [method, url, body, headers and modes as JSON].
  function pack(method, url, body, headers, credentials, mode) {
    var text = "", type = "", h = Object.assign({}, headers);
    if (typeof body === "string") { text = body; type = "text/plain;charset=UTF-8"; }
    else if (body instanceof URLSearchParams) { text = body.toString(); type = "application/x-www-form-urlencoded;charset=UTF-8"; }
    else if (body instanceof FormData) { text = body._p.map(function (p) { return '--nakedeye\r\nContent-Disposition: form-data; name="' + p[0].replace(/["\r\n]/g, "_") + '"\r\n\r\n' + p[1] + "\r\n"; }).join("") + "--nakedeye--\r\n"; type = "multipart/form-data; boundary=nakedeye"; }
    else if (body instanceof Blob) { text = body._t; type = body.type; }
    else if (body instanceof ArrayBuffer || ArrayBuffer.isView(body)) text = new TextDecoder().decode(body);
    else if (body != null) text = String(body);
    if (type && !Object.keys(h).some(function (k) { return k.toLowerCase() === "content-type"; })) h["content-type"] = type;
    return [String(method || "GET").toUpperCase(), __join(loc.href, String(url)), text, JSON.stringify({ h: h, c: credentials || "same-origin", m: mode })];
  }
  function heldAnswer(url) {
    var d = held(String(url));
    return d === null ? null : { status: 200, url: String(url), ctype: (/^data:([^,;]+)/.exec(url) || [])[1] || "text/plain", body: d, head: {} };
  }
  function opened(meta, text) { var r = JSON.parse(meta); r.body = text; return r; }
  // Sends a request; `done` gets the answer. Returns what calls it off.
  var waiting = {};
  function ask(req, counts, done) {
    var h = heldAnswer(req[1]), id = 0;
    if (h) { later(function () { done(h); }); return noop; }
    // links a page looks up ahead of a click that will never come: dozens of whole pages
    if (/"[^"]*prefetch[^"]*":|:"prefetch"/i.test(req[3])) return noop;
    id = __ask(req[0], req[1], req[2], req[3], counts);
    if (id) waiting[id] = done; else later(function () { done({ error: 1 }); });
    return function () { if (waiting[id]) { delete waiting[id]; __forget(id); } };
  }
  G.__answer = function (id, meta, text) { var f = waiting[id]; delete waiting[id]; depth = 0; if (f) try { f(opened(meta, text)); } catch (x) { errors.push(errText(x)); } };
  function fetch(input, init) {
    var from = input instanceof Request ? input : null;
    init = Object.assign({}, from, init);
    var url = from ? from.url : String(input), signal = init.signal;
    return new Promise(function (res, rej) {
      if (signal && signal.aborted) return rej(signal.reason);
      // nobody can read these answers, and nothing on the page waits for them
      if (init.mode === "no-cors") return res(new Response(null, { status: 0 }));
      var off = ask(pack(init.method, url, init.body, new Headers(init.headers).m, init.credentials, init.mode), !init.keepalive, function (r) {
        if (r.error) rej(new TypeError("Failed to fetch")); else res(new Response(r.body, { status: r.status, headers: Object.assign({ "content-type": r.ctype }, r.head), url: r.url }));
      });
      if (signal && signal.addEventListener) signal.addEventListener("abort", function () { off(); rej(signal.reason); });
    });
  }
  class XMLHttpRequest extends EventTarget {
    constructor() { super(); this.readyState = 0; this.status = 0; this.responseText = ""; this.response = ""; this.responseType = ""; this._h = {}; this._head = {}; this.upload = new EventTarget(); this.withCredentials = false; this.timeout = 0; this.responseURL = ""; this.statusText = ""; this.responseXML = null; }
    open(m, u, a) { this._m = m; this._u = u; this._sync = a === false; this._h = {}; this._go(1); }
    setRequestHeader(k, v) { this._h[k] = k in this._h ? this._h[k] + ", " + v : v; }
    getResponseHeader(k) { return this._head[String(k).toLowerCase()] ?? null; }
    getAllResponseHeaders() { var h = this._head; return Object.keys(h).map(function (k) { return k + ": " + h[k] + "\r\n"; }).join(""); }
    overrideMimeType() {}
    _say(t) { var n = this.responseText.length; send(this, t, { loaded: n, total: n }, "Progress"); }
    _go(n) { this.readyState = n; this._say("readystatechange"); }
    abort() { if (this._off && this.readyState < 4) { this._off(); this.readyState = 4; this._say("readystatechange"); this._say("abort"); this._say("loadend"); } this.readyState = 0; }
    _end(r) {
      var x = this, t;
      clearTimer(x._late);
      x.status = r.error ? 0 : r.status; x._head = Object.assign(r.ctype ? { "content-type": r.ctype } : {}, r.head); t = x.responseText = r.body || ""; x.responseURL = r.url || ""; x.statusText = r.error ? "" : "OK";
      if (!r.error) x._go(2);
      var k = x.responseType;
      x.response = k === "json" ? (function () { try { return JSON.parse(t); } catch (e) { return null; } })() : k === "arraybuffer" ? new TextEncoder().encode(t).buffer : k === "blob" ? new Blob([t], { type: r.ctype }) : k === "document" ? new DOMParser().parseFromString(t, "text/html") : t;
      x._go(4); x._say(r.error ? "error" : "load"); x._say("loadend");
    }
    send(b) {
      var x = this, req = pack(x._m, x._u, b, x._h, x.withCredentials ? "include" : "same-origin");
      if (x._sync) { var a = heldAnswer(req[1]) || __fetch.apply(null, req); x._end(Array.isArray(a) ? opened(a[0], a[1]) : a); return; }
      x._say("loadstart");
      x._off = ask(req, true, function (r) { x._end(r); });
      if (x.timeout > 0) x._late = addTimer(function () { x._off(); x.readyState = 4; x._say("readystatechange"); x._say("timeout"); x._say("loadend"); }, x.timeout, [], false);
    }
  }
  class URLSearchParams {
    constructor(s) {
      hide(this, "_p", []); hide(this, "_new", false);
      var self = this;
      if (s && typeof s === "object") { (s[Symbol.iterator] ? Array.from(s) : Object.keys(s).map(function (k) { return [k, s[k]]; })).forEach(function (p) { self._p.push([String(p[0]), String(p[1])]); }); return; }
      String(s || "").replace(/^\?/, "").split("&").forEach(function (kv) { if (!kv) return; var i = kv.indexOf("="), d = function (x) { try { return decodeURIComponent(x.replace(/\+/g, " ")); } catch (e) { return x; } }; self._p.push(i < 0 ? [d(kv), ""] : [d(kv.slice(0, i)), d(kv.slice(i + 1))]); });
    }
    get(k) { k = String(k); var p = this._p.find(function (x) { return x[0] === k; }); return p ? p[1] : null; }
    getAll(k) { k = String(k); return this._p.filter(function (x) { return x[0] === k; }).map(function (x) { return x[1]; }); }
    has(k, v) { var l = this.getAll(k); return v === undefined ? l.length > 0 : l.indexOf(String(v)) >= 0; }
    set(k, v) { k = String(k); v = String(v); for (var i = 0, p = this._p; i < p.length && p[i][0] !== k; i++); this._new = true; if (i === p.length) p.push([k, v]); else { p[i][1] = v; this._p = p.filter(function (x, j) { return j <= i || x[0] !== k; }); } }
    append(k, v) { this._new = true; this._p.push([String(k), String(v)]); }
    delete(k, v) { k = String(k); this._new = true; this._p = this._p.filter(function (x) { return x[0] !== k || v !== undefined && x[1] !== String(v); }); }
    forEach(f) { this._p.forEach(function (p) { f(p[1], p[0]); }); }
    sort() { this._new = true; this._p.sort(function (a, b) { return a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0; }); }
    get size() { return this._p.length; }
    entries() { return this._p.slice()[Symbol.iterator](); }
    keys() { return this._p.map(function (p) { return p[0]; })[Symbol.iterator](); }
    values() { return this._p.map(function (p) { return p[1]; })[Symbol.iterator](); }
    [Symbol.iterator]() { return this.entries(); }
    toString() { return this._p.map(function (p) { return p.map(formed).join("="); }).join("&"); }
  }
  // (a form's way of writing things into an address)
  function formed(s) { return encodeURIComponent(s.toWellFormed()).replace(/%20|[!'()~]/g, function (c) { return c === "%20" ? "+" : "%" + c.charCodeAt(0).toString(16).toUpperCase(); }); }
  class FormData {
    constructor(f) { hide(this, "_p", f && f.elements ? formPairs(f, null) : []); }
    append(k, v) { this._p.push([k, String(v)]); }
    set(k, v) { this.delete(k); this.append(k, v); }
    get(k) { var p = this._p.filter(function (x) { return x[0] === k; })[0]; return p ? p[1] : null; }
    getAll(k) { return this._p.filter(function (x) { return x[0] === k; }).map(function (x) { return x[1]; }); }
    has(k) { return this.get(k) !== null; }
    delete(k) { this._p = this._p.filter(function (x) { return x[0] !== k; }); }
    entries() { return this._p.slice()[Symbol.iterator](); }
    keys() { return this._p.map(function (p) { return p[0]; })[Symbol.iterator](); }
    values() { return this._p.map(function (p) { return p[1]; })[Symbol.iterator](); }
    forEach(f) { this._p.forEach(function (p) { f(p[1], p[0]); }); }
    [Symbol.iterator]() { return this.entries(); }
  }
  var blobs = {}, blobCount = 0;
  function Blob(parts, o) {
    var t = Array.from(parts || []).map(function (p) { return typeof p === "string" ? p : p && p._t !== undefined ? p._t : p instanceof ArrayBuffer || ArrayBuffer.isView(p) ? new TextDecoder().decode(p) : String(p); }).join("");
    this._t = t; this.size = t.length; this.type = o && o.type || "";
  }
  Blob.prototype.text = function () { return Promise.resolve(this._t); };
  Blob.prototype.arrayBuffer = function () { return Promise.resolve(new TextEncoder().encode(this._t).buffer); };
  Blob.prototype.slice = function (a, b, type) { return new Blob([this._t.slice(a, b)], { type: type }); };
  // what a data: or blob: address holds, or null for any other address
  function held(url) {
    if (blobs.hasOwnProperty(url)) return blobs[url];
    var m = /^data:([^,]*?)(;base64)?,([\s\S]*)$/.exec(url);
    if (!m) return null;
    if (m[2]) return __b64(m[3], 1);
    try { return decodeURIComponent(m[3]); } catch (e) { return m[3]; }
  }
  // An address with one of its parts changed.
  function altered(p, k, v) {
    p = Object.assign({}, p); v = String(v);
    if (k === "protocol") p[k] = v.split(":")[0] + ":";
    else if (k === "pathname") p[k] = v.replace(/^\/?/, "/").replace(/[?#]/g, encodeURIComponent);
    else if (k === "hash") p[k] = v && v.replace(/^#?/, "#");
    else if (k === "search") p[k] = v && v.replace(/^\??/, "?").replace(/#/g, "%23");
    else {
      v = v.split(/[\/?#]/)[0].split(":");
      if (k === "port") v = [p.hostname, v[0]]; else if (k === "hostname" || !v[1]) v[1] = p.port;
      p.host = v[0] + (v[1] && ":" + v[1]);
    }
    return p.protocol + (p.origin === "null" ? "" : "//" + p.host) + p.pathname + p.search + p.hash;
  }
  class URL {
    constructor(u, base) {
      var p = urlOf(base !== undefined ? __join(String(base), String(u)) : String(u));
      if (!p) throw new TypeError("Invalid URL: " + u);
      hide(this, "_u", p); hide(this, "_q", null);
    }
    get origin() { return this._u.origin; }
    get searchParams() { return this._q || (this._q = new URLSearchParams(this._u.search)); }
    get href() { return altered(this._u, "search", this.search); }
    set href(v) { this._u = new URL(v)._u; if (this._q) { this._q._p = new URLSearchParams(this._u.search)._p; this._q._new = false; } }
    get username() { return ""; } set username(v) {} get password() { return ""; } set password(v) {}
    toString() { return this.href; } toJSON() { return this.href; }
    static canParse(u, base) { try { return !!new URL(u, base); } catch (e) { return false; } }
    static parse(u, base) { try { return new URL(u, base); } catch (e) { return null; } }
    static createObjectURL(b) { var u = "blob:nakedeye/" + ++blobCount; blobs[u] = b && b._t || ""; return u; } static revokeObjectURL() {}
  }
  Object.getOwnPropertyNames(URL.prototype).slice(1).forEach(function (k) { Object.defineProperty(URL.prototype, k, { enumerable: true }); });
  "protocol host hostname port pathname search hash".split(" ").forEach(function (k) {
    Object.defineProperty(URL.prototype, k, { configurable: true, enumerable: true,
      get: function () { var q = this._q; if (k !== "search" || !q || !q._new) return this._u[k]; q = q.toString(); return q && "?" + q; },
      set: function (v) { var u = altered(this._u, k, v); if (urlOf(u)) this.href = k === "search" ? u : altered(urlOf(u), "search", this.search); },
    });
    Object.defineProperty(location, k, { enumerable: true, get: function () { return parts()[k]; },
      set: function (v) { visit(k === "hash" ? loc.href.split("#")[0] + "#" + String(v).replace(/^#/, "") : altered(parts(), k, v)); } });
  });
  // everything counts as in sight: an observer hears so once of each element, of several at a time
  function observer(entry) {
    function Observer(cb) { this._cb = cb; this._of = []; this._new = []; }
    Observer.prototype = {
      constructor: Observer, root: null, rootMargin: "0px", thresholds: [0],
      observe: function (el) {
        var me = this;
        if (!el || me._of.indexOf(el) >= 0) return;
        me._of.push(el);
        if (entry === seen) { if (SIGHT.push([me, el]) === 1) addTimer(sight, 100, [], false); }
        else if (entry && me._new.push(el) === 1) addTimer(function () { var l = me._new; me._new = []; if (l.length) me._cb.call(me, l.map(entry), me); }, 0, [], false);
      },
      unobserve: function (el) { [this._of, this._new].forEach(function (l) { var i = l.indexOf(el); if (i >= 0) l.splice(i, 1); }); },
      disconnect: function () { this._of = []; this._new = []; }, takeRecords: function () { return []; },
    };
    return Observer;
  }
  // What waits until it can be seen is told that it is, but not all at once: first the first few things, later
  // more and more of them. They may bring the whole rest of a page, and must not hold up the top of it.
  var SIGHT = [], sights = 8;
  function sight() {
    var now = new Map();
    SIGHT.splice(0, sights).forEach(function (x) { if (x[0]._of.indexOf(x[1]) >= 0) now.has(x[0]) ? now.get(x[0]).push(x[1]) : now.set(x[0], [x[1]]); });
    sights = SIGHT.length ? sights * 2 : 8;
    if (SIGHT.length) addTimer(sight, 100, [], false);
    now.forEach(function (l, o) { try { o._cb.call(o, l.map(seen), o); } catch (x) { errors.push(errText(x)); } });
  }
  function seen(el) { var r = el.getBoundingClientRect(); return Object.setPrototypeOf({ target: el, isIntersecting: true, intersectionRatio: 1, boundingClientRect: r, intersectionRect: r, rootBounds: document.documentElement.getBoundingClientRect(), time: CLOCK }, W.IntersectionObserverEntry.prototype); }
  function sized(el) { var r = el.getBoundingClientRect(), s = [{ inlineSize: r.width, blockSize: r.height }]; return { target: el, contentRect: r, borderBoxSize: s, contentBoxSize: s, devicePixelContentBoxSize: s }; }
  function b64d(s) { return __b64(String(s), 0); }
  function hash(alg, data) {
    var name = String(alg && alg.name || alg).toUpperCase();
    if (name !== "SHA-1" && name !== "SHA-256") throw new Error("not available");
    var bytes = data instanceof ArrayBuffer ? new Uint8Array(data) : new Uint8Array(data.buffer, data.byteOffset, data.byteLength);
    var len = bytes.length, words = new Int32Array(((len + 72) >> 6) << 4), i, t, a, b, c, d, e, f, g, h, x, y;
    for (i = 0; i < len; i++) words[i >> 2] |= bytes[i] << (24 - (i & 3) * 8);
    words[len >> 2] |= 128 << (24 - (len & 3) * 8);
    words[words.length - 2] = len / 536870912; words[words.length - 1] = len << 3;
    function rot(v, n) { return (v >>> n) | (v << (32 - n)); }
    var long = name === "SHA-256", H = [], K = [], w = new Int32Array(80);
    if (long) { // the fractions of the square and cube roots of the first primes
      for (var p = 2; K.length < 64; p++) { for (f = 2; f * f <= p && p % f; f++); if (f * f > p) { if (H.length < 8) H.push((Math.sqrt(p) * 4294967296) | 0); K.push((Math.cbrt(p) * 4294967296) | 0); } }
    } else H = [0x67452301, 0xefcdab89 | 0, 0x98badcfe | 0, 0x10325476, 0xc3d2e1f0 | 0];
    for (var at = 0; at < words.length; at += 16) {
      a = H[0]; b = H[1]; c = H[2]; d = H[3]; e = H[4]; f = H[5]; g = H[6]; h = H[7];
      for (t = 0; t < (long ? 64 : 80); t++) {
        if (t < 16) w[t] = words[at + t];
        else if (long) { x = w[t - 15]; y = w[t - 2]; w[t] = w[t - 16] + (rot(x, 7) ^ rot(x, 18) ^ (x >>> 3)) + w[t - 7] + (rot(y, 17) ^ rot(y, 19) ^ (y >>> 10)); }
        else w[t] = rot(w[t - 3] ^ w[t - 8] ^ w[t - 14] ^ w[t - 16], 31);
        if (long) {
          x = h + (rot(e, 6) ^ rot(e, 11) ^ rot(e, 25)) + ((e & f) ^ (~e & g)) + K[t] + w[t] | 0;
          y = (rot(a, 2) ^ rot(a, 13) ^ rot(a, 22)) + ((a & b) ^ (a & c) ^ (b & c)) | 0;
          h = g; g = f; f = e; e = d + x | 0; d = c; c = b; b = a; a = x + y | 0;
        } else {
          x = t < 20 ? ((b & c) | (~b & d)) + 0x5a827999 : t < 40 ? (b ^ c ^ d) + 0x6ed9eba1 : t < 60 ? ((b & c) | (b & d) | (c & d)) - 0x70e44324 : (b ^ c ^ d) - 0x359d3e2a;
          y = rot(a, 27) + e + w[t] + x | 0;
          e = d; d = c; c = rot(b, 2); b = a; a = y;
        }
      }
      [a, b, c, d, e, f, g, h].slice(0, H.length).forEach(function (v, j) { H[j] = H[j] + v | 0; });
    }
    var out = new DataView(new ArrayBuffer(H.length * 4));
    H.forEach(function (v, j) { out.setInt32(j * 4, v); });
    return out.buffer;
  }

  var W = {
    window: G, self: G, top: G, parent: G, frames: G, globalThis: G, document: document, location: location,
    navigator: { userAgent: __ua, appVersion: __ua.replace(/^Mozilla\//, ""), appName: "Netscape", product: "Gecko", language: "en-US", languages: ["en-US", "en"], platform: /Windows/.test(__ua) ? "Win32" : "Linux x86_64", cookieEnabled: true, onLine: true, webdriver: false, hardwareConcurrency: 4, deviceMemory: 8, maxTouchPoints: 0, vendor: "", doNotTrack: "1", plugins: [], mimeTypes: [], pdfViewerEnabled: false, javaEnabled: function () { return false; }, sendBeacon: function () { return true; }, clipboard: { writeText: function () { return Promise.resolve(); } }, serviceWorker: { ready: new Promise(function () {}), controller: null, register: function () { return new Promise(function () {}); }, getRegistration: function () { return Promise.resolve(); }, getRegistrations: function () { return Promise.resolve([]); }, addEventListener: function () {}, removeEventListener: function () {} }, permissions: { query: function () { return Promise.resolve({ state: "prompt", onchange: null, addEventListener: function () {} }); } }, userAgentData: undefined, appCodeName: "Mozilla", productSub: "20030107", vendorSub: "", connection: quiet({ effectiveType: "4g", saveData: false, downlink: 10, rtt: 50 }), userActivation: { hasBeenActive: false, isActive: false }, getGamepads: function () { return []; }, vibrate: function () { return false; }, locks: { request: function (name, a, b) { var f = b || a; return Promise.resolve().then(function () { return f({ name: name, mode: "exclusive" }); }); }, query: function () { return Promise.resolve({ held: [], pending: [] }); } }, geolocation: { getCurrentPosition: function (_, no) { if (no) later(function () { no({ code: 1, message: "denied" }); }); }, watchPosition: function () { return 0; }, clearWatch: noop } },
    screen: { width: 1280, height: 800, availWidth: 1280, availHeight: 800, availLeft: 0, availTop: 0, colorDepth: 24, pixelDepth: 24, orientation: quiet({ type: "landscape-primary", angle: 0 }) },
    opener: null, length: 0, status: "", screenX: 0, screenY: 0, screenLeft: 0, screenTop: 0,
    innerWidth: 1280, innerHeight: 800, outerWidth: 1280, outerHeight: 800, devicePixelRatio: 1, scrollX: 0, scrollY: 0, pageXOffset: 0, pageYOffset: 0, closed: false, isSecureContext: true, origin: "",
    history: { length: 1, state: null, pushState: function (s, t, u) { this.state = s; if (u != null) loc.href = __join(loc.href, String(u)); }, replaceState: function (s, t, u) { this.state = s; if (u != null) loc.href = __join(loc.href, String(u)); }, back: function () {}, forward: function () {}, go: function () {}, scrollRestoration: "auto" },
    localStorage: new Storage(), sessionStorage: new Storage(), Storage: Storage,
    Node: Node, Element: Element, HTMLElement: HTMLElement, ShadowRoot: ShadowRoot, NodeList: NodeList, HTMLCollection: NodeList, DOMParser: function () { this.parseFromString = function (h, t) { var d = newDocument(); d.childNodes = build(h, /xml/.test(t) ? 2 : 0); d.childNodes.forEach(function (n) { n.parentNode = d; }); return d; }; }, SVGElement: SVGElement, HTMLDocument: Document, Document: Document, DocumentFragment: DocumentFragment, Text: Text, Comment: Comment, CharacterData: Node, EventTarget: EventTarget,
    Headers: Headers, Response: Response, Request: Request, fetch: fetch, XMLHttpRequest: XMLHttpRequest,
    URL: URL, URLSearchParams: URLSearchParams, FormData: FormData, Blob: Blob, File: function (parts, name, o) { var f = new Blob(parts, o); f.name = String(name); return f; }, FileReader: function () {}, AbortController: AbortController, AbortSignal: AbortSignal,
    ReadableStream: ReadableStream, WritableStream: WritableStream, TransformStream: TransformStream, TextEncoder: TextEncoder, TextDecoder: TextDecoder, Intl: Intl, MessageChannel: MessageChannel, MessagePort: MessagePort, DOMException: DOMException,
    TextDecoderStream: function () { var d = new TextDecoder(); return new TransformStream({ transform: function (x, c) { c.enqueue(d.decode(x, { stream: true })); } }); },
    TextEncoderStream: function () { var e = new TextEncoder(); return new TransformStream({ transform: function (x, c) { c.enqueue(e.encode(x)); } }); },
    structuredClone: function (v) { return clone(v, new Map()); },
    reportError: function (e) { errors.push(errText(e)); },
    indexedDB: { open: idbRequest, deleteDatabase: idbRequest, databases: function () { return Promise.resolve([]); }, cmp: function () { return 0; } }, IDBKeyRange: { only: function (v) { return v; }, bound: function () { return null; }, lowerBound: function () { return null; }, upperBound: function () { return null; } },
    WebSocket: function (u) { return quiet({ url: u, readyState: 0 }); }, EventSource: function (u) { return quiet({ url: u, readyState: 0 }); }, Worker: function () { return quiet(); }, BroadcastChannel: function (n) { return quiet({ name: n }); },
    Notification: { permission: "denied", requestPermission: function () { return Promise.resolve("denied"); } },
    CSSStyleSheet: CSSStyleSheet, Range: Range, DOMMatrix: DOMMatrix, DOMMatrixReadOnly: DOMMatrix, WebKitCSSMatrix: DOMMatrix, DOMPoint: DOMPoint, DOMPointReadOnly: DOMPoint,
    XMLSerializer: function () { this.serializeToString = function (n) { return ser(n.nodeType === 9 ? n.documentElement : n); }; },
    FontFace: function (family) { var f = this; f.family = family; f.status = "loaded"; f.load = function () { return Promise.resolve(f); }; },
    Audio: function (src) { var a = document.createElement("audio"); if (src) a.src = src; return a; },
    visualViewport: quiet({ width: 1280, height: 800, scale: 1, offsetTop: 0, offsetLeft: 0, pageTop: 0, pageLeft: 0 }),
    setTimeout: function (f, ms) { return addTimer(f, ms, Array.prototype.slice.call(arguments, 2), false); },
    setInterval: function (f, ms) { return addTimer(f, ms, Array.prototype.slice.call(arguments, 2), true); },
    clearTimeout: clearTimer, clearInterval: clearTimer,
    requestAnimationFrame: function (f) { return addTimer(function () { frames++; f(CLOCK); }, frames < 60 ? 16 : 100, [], false); }, cancelAnimationFrame: clearTimer,
    requestIdleCallback: function (f) { return addTimer(function () { f({ didTimeout: false, timeRemaining: function () { return 50; } }); }, 1, [], false); }, cancelIdleCallback: clearTimer,
    queueMicrotask: function (f) { Promise.resolve().then(f); },
    setImmediate: function (f) { return addTimer(f, 0, [], false); },
    getComputedStyle: function (e) { var m = e && e.getAttribute ? parseStyle(e.getAttribute("style")) : {}; return new Proxy({ getPropertyValue: function (k) { return m[k] || ""; } }, { get: function (t, k) { if (k in t) return t[k]; if (k === "display") return m.display || "block"; if (k === "visibility") return m.visibility || "visible"; return typeof k === "string" ? m[kebab(k)] || "" : undefined; } }); },
    matchMedia: function (q) { var w = /max-width:\s*(\d+)/.exec(q), mn = /min-width:\s*(\d+)/.exec(q); var r = w ? 1280 <= +w[1] : mn ? 1280 >= +mn[1] : /prefers-color-scheme:\s*light|screen|all/.test(q) && !/reduce|dark|print/.test(q); return { matches: !!r, media: q, addListener: function () {}, removeListener: function () {}, addEventListener: function () {}, removeEventListener: function () {}, onchange: null }; },
    IntersectionObserver: observer(seen), ResizeObserver: observer(sized), MutationObserver: MutationObserver, PerformanceObserver: function () { return { observe: noop, disconnect: noop, takeRecords: function () { return []; } }; },
    customElements: customElements,
    performance: { now: function () { return CLOCK; }, mark: function () {}, measure: function () {}, clearMarks: function () {}, clearMeasures: function () {}, getEntries: function () { return []; }, getEntriesByType: function (t) { return t === "navigation" ? [{ type: "navigate", name: __url, entryType: t, startTime: 0, duration: 0, responseStart: 0, responseEnd: 0, domInteractive: 0, domContentLoadedEventEnd: 0, loadEventStart: 0, loadEventEnd: 0, activationStart: 0, transferSize: 0 }] : []; }, getEntriesByName: function () { return []; }, addEventListener: function () {}, timing: { navigationStart: NOW, fetchStart: NOW, responseStart: NOW, responseEnd: NOW, domInteractive: NOW, domContentLoadedEventStart: NOW, domContentLoadedEventEnd: NOW, loadEventStart: NOW, loadEventEnd: NOW }, navigation: { type: 0 }, timeOrigin: NOW, clearResourceTimings: noop, setResourceTimingBufferSize: noop, toJSON: function () { return {}; } },
    crypto: { getRandomValues: function (a) { for (var i = 0; i < a.length; i++) a[i] = Math.floor(Math.random() * 256); return a; }, randomUUID: function () { return "10000000-1000-4000-8000-100000000000".replace(/[018]/g, function (c) { return (c ^ (Math.random() * 16) >> (c / 4)).toString(16); }); }, subtle: { digest: function (alg, data) { return new Promise(function (ok) { ok(hash(alg, data)); }); } } },
    btoa: function (s) { return __b64(String(s), 2); }, atob: b64d,
    alert: function (m) { dialogs.push("alert: " + m); }, confirm: function (m) { dialogs.push("confirm: " + m); return true; }, prompt: function (m) { dialogs.push("prompt: " + m); return null; },
    open: function (u, t) { t = String(t || ""); if (u && !framed(t) && (acting || /^_(self|top|parent)$/i.test(t))) navTo = __join(loc.href, String(u)); return null; }, close: function () {}, print: function () {}, focus: function () {}, blur: function () {}, stop: function () {},
    scrollTo: function () {}, scrollBy: function () {}, scroll: function () {}, getSelection: function () { return document.getSelection(); },
    postMessage: function (d) { later(function () { send(G, "message", { data: d, source: G, origin: location.origin }, "Message"); }); },
    console: { log: function () {}, info: function () {}, warn: note, error: note, debug: function () {}, trace: function () {}, dir: function () {}, table: function () {}, group: function () {}, groupEnd: function () {}, groupCollapsed: function () {}, time: function () {}, timeEnd: function () {}, assert: function () {}, count: function () {} },
    Image: function (w, h) { var i = make("img"); if (w !== undefined) i.width = w; if (h !== undefined) i.height = h; return i; }, Option: function (t, v, as, on) { var o = make("option"); o.textContent = t || ""; if (v !== undefined) give(o, "value", v); if (as) give(o, "selected", ""); if (on) o._s = true; return o; },
    XPathEvaluator: function () { this.evaluate = function () { return { snapshotLength: 0, snapshotItem: function () { return null; }, iterateNext: function () { return null; } }; }; this.createExpression = function () { return { evaluate: this.evaluate }; }; },
    XPathResult: { ORDERED_NODE_SNAPSHOT_TYPE: 7, FIRST_ORDERED_NODE_TYPE: 9, ANY_TYPE: 0 },
    NodeFilter: { SHOW_ALL: -1, SHOW_ELEMENT: 1, SHOW_TEXT: 4, SHOW_COMMENT: 128, FILTER_ACCEPT: 1, FILTER_REJECT: 2, FILTER_SKIP: 3 },
    CSS: {
      // (what the style reader makes something of, and what is no other browser's own)
      supports: function (a, b) { return !/-(ms|moz|apple|o)-|touch-callout|overflow-scrolling|anchor|view-transition|-(timeline|range)/.test(a + b) !== /^\s*not\b/.test(a); },
      escape: function (s) {
        return String(s).replace(/^-?\d|^-$|[^\w\x80-\uffff-]/g, function (c) {
          var l = c[c.length - 1], n = l.charCodeAt(0);
          return n ? (c.length > 1 ? "-" : "") + "\\" + (/\d/.test(l) || n < 32 || n === 127 ? n.toString(16) + " " : l) : "\ufffd";
        });
      },
    },
  };
  Object.assign(W, KINDS);
  W.Image.prototype = FACES.img; W.Audio.prototype = FACES.audio; W.Option.prototype = FACES.option;
  W.HTMLScriptElement.supports = function (t) { return t === "classic" || t === "module" || t === "importmap"; };
  W.CharacterData = CharacterData; W.DOMTokenList = ClassList; W.MutationRecord = Change; 
  for (var kind in EVENTS) W[kind + "Event"] = EVENTS[kind];
  "NONE CAPTURING_PHASE AT_TARGET BUBBLING_PHASE".split(" ").forEach(function (n, i) { Event[n] = Event.prototype[n] = i; });
  "ELEMENT ATTRIBUTE TEXT CDATA_SECTION ENTITY_REFERENCE ENTITY PROCESSING_INSTRUCTION COMMENT DOCUMENT DOCUMENT_TYPE DOCUMENT_FRAGMENT".split(" ").forEach(function (n, i) { Node[n + "_NODE"] = Node.prototype[n + "_NODE"] = i + 1; });
  "DISCONNECTED PRECEDING FOLLOWING CONTAINS CONTAINED_BY IMPLEMENTATION_SPECIFIC".split(" ").forEach(function (n, i) { n = "DOCUMENT_POSITION_" + n; Node[n] = Node.prototype[n] = 1 << i; });
  "UNSENT OPENED HEADERS_RECEIVED LOADING DONE".split(" ").forEach(function (n, i) { XMLHttpRequest[n] = XMLHttpRequest.prototype[n] = i; });
  W.PerformanceObserver.supportedEntryTypes = [];
  W.webkitURL = URL; W.WebKitMutationObserver = W.MutationObserver; W.clientInformation = W.navigator;
  // names that pages test things against, or hang their own additions on
  ("MathMLElement SVGAnimatedString ElementInternals ValidityState StaticRange RadioNodeList HTMLFormControlsCollection DOMStringList TimeRanges CanvasRenderingContext2D PerformanceEntry PerformanceResourceTiming PerformanceNavigationTiming PerformanceMark PerformanceMeasure PerformanceObserverEntryList ResizeObserverEntry IntersectionObserverEntry DOMImplementation NamedNodeMap Attr Selection DOMStringMap CSSStyleDeclaration CSSRule CSSStyleRule CSSRuleList CSSGroupingRule CSSConditionRule CSSMediaRule CSSSupportsRule CSSKeyframesRule CSSKeyframeRule CSSFontFaceRule CSSImportRule StyleSheet StyleSheetList MediaList DOMRect DOMRectReadOnly FileList DataTransfer TreeWalker NodeIterator DocumentType XMLDocument CDATASection ProcessingInstruction HTMLAllCollection HTMLOptionsCollection AbstractRange MessagePort MediaQueryList MediaError TextTrack TextTrackList TextTrackCueList PluginArray Plugin MimeTypeArray MimeType SVGLength SVGPoint SVGMatrix SVGRect SVGTransform SVGNumber IDBRequest IDBDatabase IDBTransaction IDBObjectStore IDBIndex IDBCursor").split(" ").forEach(function (n) { W[n] = function () {}; });
  W.IntersectionObserverEntry.prototype.intersectionRatio = 0; W.IntersectionObserverEntry.prototype.isIntersecting = false;
  // one of a kind: each gets a prototype, where pages look for its functions and hang theirs
  ["History", "Navigator", "Screen", "Performance", "Crypto", "Location"].forEach(function (k) {
    var o = W[k.toLowerCase()], p = (W[k] = function () {}).prototype;
    Object.keys(o).forEach(function (n) { var f = Object.getOwnPropertyDescriptor(o, n).value; if (typeof f === "function") { p[n] = f; delete o[n]; } });
    Object.setPrototypeOf(o, p);
  });
  (W.Window = function () {}).prototype = Object.create(__named(IDS, EventTarget.prototype)); Object.setPrototypeOf(G, W.Window.prototype);
  // what Object.prototype.toString says of things: pages tell a list or an element from a plain object by it
  Object.keys(W).forEach(function (k) { var p = typeof W[k] === "function" && W[k].prototype; if (p && !hasOwn.call(p, Symbol.toStringTag)) hide(p, Symbol.toStringTag, k); });
  hide(G, Symbol.toStringTag, "Window");
  Object.keys(W).forEach(function (k) { try { G[k] = W[k]; } catch (e) {} });
  // (var name = {...} gives a text in browsers)
  var title = ""; Object.defineProperty(G, "name", { get: function () { return title; }, set: function (v) { title = String(v); }, configurable: true, enumerable: true });
  Object.defineProperty(G, "origin", { get: function () { return location.origin; }, set: function (v) { Object.defineProperty(G, "origin", { value: v, writable: true, configurable: true }); }, configurable: true });
  Object.defineProperty(Node.prototype, "baseURI", { get: function () { var b = document.querySelector("base[href]"); return b ? __join(location.href, b.getAttribute("href")) : location.href; }, configurable: true });
  handlers(G); handlers(Document.prototype);
  "onhashchange onmessage onpagehide onpageshow onpopstate onstorage onunload".split(" ").forEach(function (k) { G[k] = null; });
  G.Date = (function (D) {
    var P = D.prototype, tor = /Firefox/.test(__ua), off = P.getTimezoneOffset;
    function Date(a) {
      var now = NOW + CLOCK, n = arguments.length;
      return new.target ? Reflect.construct(D, !n ? [now] : !tor ? arguments : [n > 1 ? D.UTC.apply(D, arguments) : typeof a === "string" ? Date.parse(a) : a], new.target) : new D(now).toString();
    }
    Date.prototype = P; P.constructor = Date; Date.now = function () { return NOW + CLOCK; }; Date.parse = D.parse; Date.UTC = D.UTC;
    if (tor) {
      // Over Tor no page learns your time zone: it is UTC for everyone, as in Tor Browser.
      Date.parse = function (s) { var t = D.parse(s); return t - (/(z|gmt|utc|[-+]\d\d:?\d\d|\d-\d\d-\d\d|\))\s*$/i.test(s) ? 0 : off.call(new D(t)) * 6e4); };
      "FullYear Month Date Day Hours Minutes Seconds Milliseconds".split(" ").forEach(function (k) { P["get" + k] = P["getUTC" + k]; if (k !== "Day") P["set" + k] = P["setUTC" + k]; });
      P.getTimezoneOffset = function () { return isNaN(this) ? NaN : 0; };
      P.toString = function () { return isNaN(this) ? "Invalid Date" : this.toUTCString().replace(/,? (\d+) (\w+) (\d+) (\S+) GMT/, " $2 $1 $3 $4 GMT+0000 (Coordinated Universal Time)"); };
      P.toDateString = function () { return this.toString().slice(0, 15); }; P.toTimeString = function () { return this.toString().slice(16); };
    }
    return Date;
  })(Date);

  // ---------------- host entry points ----------------
  G.__kit = KIT = [HTMLElement.prototype, Text.prototype, Comment.prototype, DocumentFragment.prototype, FACES, NONE, look, known, attach, SVGElement.prototype, DRAWN, IDS];
  G.__load = function (top, n) {
    var html = top.filter(function (n) { return n.localName === "html"; })[0];
    ids = Math.max(ids, n); html.parentNode = document; document.childNodes = [html]; document._e = null; LATER = [];
  };
  G.__scripts = function () {
    // [id, src|null, code|null, is a module], in the order a browser runs them: modules and deferred files last
    var now = [], after = [];
    document.scripts.forEach(function (s) {
      var t = (s.getAttribute("type") || "").toLowerCase(), src = s.getAttribute("src"), m = t === "module";
      if ((t && !m && !/javascript|ecmascript/.test(t)) || s.hasAttribute("nomodule")) return;
      var last = m || (src && s.hasAttribute("defer")), code = src ? held(src) : s.textContent;
      byInjected[s._id] = s;
      (last ? after : now).push([s._id, code === null ? src : null, code, m]);
    });
    return JSON.stringify(now.concat(after));
  };
  G.__byId = function (id) { var r = null; if (document._id === id) return document; [document].concat(ROOTS).some(function (t) { return walk(t, function (e) { if (e._id === id) { r = e; return true; } }); }); return r; };
  G.__begin = function (id) { written(unwritten, true); document.currentScript = byInjected[id] || null; };
  G.__injected = function () { if (!injected.length) return ""; var q = injected; injected = []; return JSON.stringify(q); };
  G.__loaded = function (id, ok) { written(unwritten, true); document.currentScript = null; var s = byInjected[id]; delete byInjected[id]; if (s && s.hasAttribute("src")) send(s, ok ? "load" : "error"); };
  G.__ready = function () {
    written(unwritten, true); document.currentScript = null;
    document.readyState = "interactive";
    send(document, "readystatechange"); send(document, "DOMContentLoaded", { bubbles: true });
    document.readyState = "complete";
    send(document, "readystatechange");
    // (<body onload="..."> is the window's)
    var b = document.body, h = b && handler(b, "load");
    if (h) G.addEventListener("load", h);
    send(G, "load"); send(G, "pageshow", null, "PageTransition");
  };
  // run the earliest timer due by `limit` virtual ms; returns 0 if one ran, else how long until the next is due
  G.__tick = function (limit) {
    if (!timers.length) return Infinity;
    var best = 0;
    for (var i = 1; i < timers.length; i++) if (timers[i].at < timers[best].at) best = i;
    var t = timers[best];
    if (t.at > limit) return t.at - limit;
    CLOCK = Math.max(CLOCK, t.at); depth = t.depth;
    if (t.rep) t.at = CLOCK + t.ms; else timers.splice(best, 1);
    try { t.f.apply(G, t.args); } catch (x) { errors.push(errText(x)); }
    return 0;
  };
  G.__shown = function () { return shown; };
  G.__root = function () { return document.documentElement; };
  // what is not in a node's markup but shows: its number, what was typed or ticked, whether a click does something
  G.__marks = function (n) {
    var m = ["data-ne-id", n._id], t = n.localName;
    if (t === "input" || t === "textarea" || t === "select" || t === "option") {
      if ("_v" in n && t !== "option") m.push("data-ne-value", n._v);
      if ("_c" in n) m.push(n._c ? "data-ne-checked" : "data-ne-unchecked", "");
      if ("_s" in n) m.push(n._s ? "data-ne-selected" : "data-ne-unselected", "");
    }
    if (n._l && n._l.click && n._l.click.some(function (l) { return l.f || n.onclick; }) || raw(n, "onclick") !== null) m.push("data-ne-click", "");
    if (n._pop) m.push("data-ne-open", "");
    return m;
  };
  // where the inside of a node comes from when it is not its own children: [node, style text, more style text]
  G.__inside = function (n) {
    var t = n.localName;
    if (t === "template") return [n.content];
    if (n._css && n._css._wrote) return [n, sheetText(n._css)];
    if (t === "head" && document._sheets) return [n, null, Array.from(document._sheets).map(function (x) { return x && x.cssRules ? sheetText(x) : ""; }).join("\n")];
    return [n];
  };
  G.__nav = function () { var n = navTo; navTo = null; return n === null || (typeof n === "string" ? !/^https?:/i.test(n) : /^(about|javascript|data|blob):/i.test(n.url)) ? "" : JSON.stringify(n); };
  G.__dialogs = function () { var d = dialogs; dialogs = []; return JSON.stringify(d); };
  G.__errors = function () { var e = errors.concat(notes); errors = []; notes = []; return JSON.stringify(e); };
  G.__err = function (x) { errors.push(String(x)); };
  // What the person does sends all that a mouse or a keyboard would: some menus open on the way down, not on
  // the click.
  function mouse(e, all) { all.split(" ").forEach(function (t) { var p = /^p/.test(t), d = /down/.test(t); send(e, t, { bubbles: !/enter/.test(t), cancelable: true, composed: true, buttons: d ? 1 : 0, detail: /(down|up)$/.test(t) && !p ? 1 : 0, pointerType: "mouse", pointerId: 1, isPrimary: true }, p ? "Pointer" : "Mouse"); }); }
  G.__click = function (id) {
    var e = __byId(id); if (!e) return 0; acting = true;
    mouse(e, "pointerover pointerenter mouseover mouseenter pointermove mousemove pointerdown mousedown");
    (e.closest("button,input,select,textarea,a,[tabindex]") || e).focus();
    mouse(e, "pointerup mouseup");
    press(e, true); return 1;
  };
  G.__set = function (id, v, kind) {
    var e = __byId(id); if (!e) return 0; acting = true;
    if (kind === "check") e.checked = v === "true"; else e.value = v;
    send(e, "input", Object.assign({ data: null, inputType: "insertText" }, UP), kind === "check" ? "" : "Input"); send(e, "change", { bubbles: true });
    return 1;
  };
  G.__submit = function (id, subId) { var f = __byId(id); if (!f) return 0; acting = true; submitForm(f, subId ? __byId(subId) : null, true); return 1; };
  var KEYS = { Backspace: 8, Tab: 9, Enter: 13, Escape: 27, " ": 32, PageUp: 33, PageDown: 34, End: 35, Home: 36, ArrowLeft: 37, ArrowUp: 38, ArrowRight: 39, ArrowDown: 40, Delete: 46 };
  G.__key = function (id, k) {
    var e = __byId(id), n = KEYS[k] || k.toUpperCase().charCodeAt(0), o = { bubbles: true, cancelable: true, composed: true, key: k, code: k.length > 1 ? k : k === " " ? "Space" : /\d/.test(k) ? "Digit" + k : "Key" + k.toUpperCase(), keyCode: n, which: n };
    if (!e) return 0; acting = true; e.focus();
    if (send(e, "keydown", o, "Keyboard") && (k.length < 2 || n === 13)) send(e, "keypress", o, "Keyboard");
    send(e, "keyup", o, "Keyboard"); return 1;
  };
  G.__setUrl = function (u) { loc.href = u; };
})();
