// nakedeye's mini page model: just enough DOM for ordinary page scripts to build their
// content. Runs inside QuickJS with no access to anything but the host calls below.
// Host: __parse(html, isFragment) -> JSON tree, __fetch(method, url, body, headersJSON) -> JSON,
// __cookie(setValueOrNull) -> string, __join(base, rel) -> string, __log(text).
"use strict";
(function () {
  var G = globalThis;
  var NOW = __now0, CLOCK = 0;
  var ids = 0, timers = [], timerSeq = 0, dialogs = [], navTo = null, errors = [];
  var VOID = /^(area|base|br|col|embed|hr|img|input|link|meta|param|source|track|wbr)$/;
  var RAW = /^(script|style|textarea|title|xmp|noscript)$/;

  function esc(s, attr) {
    s = String(s).replace(/&/g, "&amp;");
    return attr ? s.replace(/"/g, "&quot;") : s.replace(/</g, "&lt;").replace(/>/g, "&gt;");
  }
  function camel(s) { return s.replace(/-([a-z])/g, function (_, c) { return c.toUpperCase(); }); }
  function kebab(s) { return s.replace(/[A-Z]/g, function (c) { return "-" + c.toLowerCase(); }); }

  // ---------------- events ----------------
  class Event {
    constructor(type, o) {
      o = o || {};
      this.type = type; this.bubbles = !!o.bubbles; this.cancelable = !!o.cancelable;
      this.defaultPrevented = false; this.target = null; this.currentTarget = null;
      this._stop = false; this.detail = o.detail; this.timeStamp = CLOCK; this.isTrusted = false;
      this.key = o.key || ""; this.button = 0;
    }
    preventDefault() { if (this.cancelable !== false) this.defaultPrevented = true; }
    stopPropagation() { this._stop = true; }
    stopImmediatePropagation() { this._stop = true; this._imm = true; }
    composedPath() { var p = [], n = this.target; while (n) { p.push(n); n = n.parentNode; } p.push(G); return p; }
    initEvent(t, b, c) { this.type = t; this.bubbles = b; this.cancelable = c; }
  }
  class CustomEvent extends Event {}
  class Target {
    addEventListener(t, f, o) {
      if (!f) return;
      var L = this._l || (this._l = {});
      (L[t] || (L[t] = [])).push({ f: f, once: o && o.once });
    }
    removeEventListener(t, f) {
      var L = this._l && this._l[t];
      if (L) this._l[t] = L.filter(function (x) { return x.f !== f; });
    }
    _fire(e) {
      var L = this._l && this._l[e.type];
      var h = this["on" + e.type];
      e.currentTarget = this;
      if (typeof h !== "function" && this.getAttribute) {
        var code = this.getAttribute("on" + e.type);
        if (code) { try { h = new Function("event", code); } catch (x) { errors.push(String(x)); } }
      }
      if (typeof h === "function" && call(h, this, e) === false) e.preventDefault();
      if (!L) return;
      L = L.slice();
      for (var i = 0; i < L.length && !e._imm; i++) {
        if (L[i].once) this.removeEventListener(e.type, L[i].f);
        var f = L[i].f;
        call(typeof f === "function" ? f : f.handleEvent, typeof f === "function" ? this : f, e);
      }
    }
    dispatchEvent(e) {
      e.target = this;
      var path = [], n = this;
      while (n) { path.push(n); n = n.parentNode; }
      if (path[path.length - 1] === document) path.push(G);
      for (var i = 0; i < path.length; i++) {
        path[i]._fire(e);
        if (e._stop || (!e.bubbles && i === 0)) break;
      }
      return !e.defaultPrevented;
    }
  }
  function call(f, self, a) {
    try { return f.call(self, a); } catch (x) { errors.push(errText(x)); }
  }
  function errText(x) { return x && x.stack ? String(x) + "\n" + x.stack : String(x); }

  // ---------------- nodes ----------------
  class Node extends Target {
    constructor(t) { super(); this.nodeType = t; this.parentNode = null; this.childNodes = []; this._id = ++ids; }
    get parentElement() { var p = this.parentNode; return p && p.nodeType === 1 ? p : null; }
    get firstChild() { return this.childNodes[0] || null; }
    get lastChild() { return this.childNodes[this.childNodes.length - 1] || null; }
    get nextSibling() { var p = this.parentNode; if (!p) return null; return p.childNodes[p.childNodes.indexOf(this) + 1] || null; }
    get previousSibling() { var p = this.parentNode; if (!p) return null; return p.childNodes[p.childNodes.indexOf(this) - 1] || null; }
    get ownerDocument() { return document; }
    get isConnected() { var n = this; while (n.parentNode) n = n.parentNode; return n === document; }
    getRootNode() { var n = this; while (n.parentNode) n = n.parentNode; return n; }
    hasChildNodes() { return this.childNodes.length > 0; }
    contains(o) { while (o) { if (o === this) return true; o = o.parentNode; } return false; }
    _adopt(c) {
      if (c.nodeType === 11) { var k = c.childNodes.slice(); c.childNodes = []; k.forEach(function (x) { x.parentNode = null; }); return k; }
      if (c.parentNode) c.parentNode.removeChild(c);
      return [c];
    }
    appendChild(c) { return this.insertBefore(c, null); }
    insertBefore(c, ref) {
      if (typeof c === "string") c = document.createTextNode(c);
      var list = this._adopt(c), i = ref ? this.childNodes.indexOf(ref) : -1;
      if (i < 0) i = this.childNodes.length;
      for (var j = 0; j < list.length; j++) { list[j].parentNode = this; this.childNodes.splice(i + j, 0, list[j]); }
      list.forEach(function (n) { n._connected && n._connected(); });
      return c;
    }
    removeChild(c) { var i = this.childNodes.indexOf(c); if (i >= 0) { this.childNodes.splice(i, 1); c.parentNode = null; } return c; }
    replaceChild(n, o) { this.insertBefore(n, o); return this.removeChild(o); }
    remove() { if (this.parentNode) this.parentNode.removeChild(this); }
    before() { var p = this.parentNode, self = this; if (p) Array.prototype.forEach.call(arguments, function (n) { p.insertBefore(typeof n === "string" ? document.createTextNode(n) : n, self); }); }
    after() { var p = this.parentNode; if (!p) return; var ref = this.nextSibling; Array.prototype.forEach.call(arguments, function (n) { p.insertBefore(typeof n === "string" ? document.createTextNode(n) : n, ref); }); }
    replaceWith() { var p = this.parentNode; if (!p) return; this.before.apply(this, arguments); p.removeChild(this); }
    append() { var s = this; Array.prototype.forEach.call(arguments, function (n) { s.appendChild(typeof n === "string" ? document.createTextNode(n) : n); }); }
    prepend() { var s = this, f = this.firstChild; Array.prototype.forEach.call(arguments, function (n) { s.insertBefore(typeof n === "string" ? document.createTextNode(n) : n, f); }); }
    replaceChildren() { this.childNodes.forEach(function (c) { c.parentNode = null; }); this.childNodes = []; this.append.apply(this, arguments); }
    get textContent() {
      if (this.nodeType === 3 || this.nodeType === 8) return this.data;
      var s = ""; this.childNodes.forEach(function (c) { if (c.nodeType !== 8) s += c.textContent; }); return s;
    }
    set textContent(v) {
      if (this.nodeType === 3 || this.nodeType === 8) { this.data = String(v); return; }
      this.replaceChildren(); if (v !== "" && v != null) this.appendChild(document.createTextNode(String(v)));
    }
    get nodeValue() { return this.nodeType === 1 ? null : this.data; }
    set nodeValue(v) { if (this.nodeType !== 1) this.data = String(v); }
    cloneNode(deep) {
      var n;
      if (this.nodeType === 3) return document.createTextNode(this.data);
      if (this.nodeType === 8) return document.createComment(this.data);
      if (this.nodeType === 11) n = document.createDocumentFragment();
      else { n = document.createElement(this.localName); n._a = this._a.map(function (a) { return [a[0], a[1]]; }); if ("_v" in this) n._v = this._v; if (this._content) n._content = this._content.cloneNode(true); }
      if (deep) this.childNodes.forEach(function (c) { n.appendChild(c.cloneNode(true)); });
      return n;
    }
    normalize() {}
    compareDocumentPosition(o) { return this.contains(o) ? 20 : 4; }
    isEqualNode(o) { return o && o.outerHTML === this.outerHTML; }
    isSameNode(o) { return o === this; }
  }
  class Text extends Node {
    constructor(d) { super(3); this.data = String(d); }
    get nodeName() { return "#text"; }
    get wholeText() { return this.data; }
    get length() { return this.data.length; }
  }
  class Comment extends Node {
    constructor(d) { super(8); this.data = String(d); }
    get nodeName() { return "#comment"; }
  }

  function elems(n) { return n.childNodes.filter(function (c) { return c.nodeType === 1; }); }
  function walk(n, f) { for (var i = 0; i < n.childNodes.length; i++) { var c = n.childNodes[i]; if (c.nodeType === 1) { if (f(c) === true) return true; if (walk(c, f) === true) return true; } } }
  function all(n, test) { var r = []; walk(n, function (e) { if (test(e)) r.push(e); }); return r; }

  class Parent extends Node {
    get children() { return elems(this); }
    get childElementCount() { return elems(this).length; }
    get firstElementChild() { return elems(this)[0] || null; }
    get lastElementChild() { var e = elems(this); return e[e.length - 1] || null; }
    querySelector(s) { var m = compile(s), r = null; walk(this, function (e) { if (m(e)) { r = e; return true; } }); return r; }
    querySelectorAll(s) { var m = compile(s); return list(all(this, m)); }
    getElementsByTagName(t) { t = t.toLowerCase(); return list(all(this, function (e) { return t === "*" || e.localName === t; })); }
    getElementsByClassName(c) { var cs = String(c).split(/\s+/).filter(Boolean); return list(all(this, function (e) { var k = e.classList; return cs.every(function (x) { return k.contains(x); }); })); }
    getElementsByName(nm) { return list(all(this, function (e) { return e.getAttribute("name") === nm; })); }
  }
  function list(a) { a.item = function (i) { return a[i] || null; }; return a; }

  class DocumentFragment extends Parent {
    constructor() { super(11); }
    get nodeName() { return "#document-fragment"; }
    getElementById(id) { var r = null; walk(this, function (e) { if (e.id === id) { r = e; return true; } }); return r; }
    get innerHTML() { return this.childNodes.map(ser).join(""); }
  }

  class ClassList {
    constructor(e) { this.e = e; }
    _g() { return (this.e.getAttribute("class") || "").split(/\s+/).filter(Boolean); }
    _s(a) { this.e.setAttribute("class", a.join(" ")); }
    contains(c) { return this._g().indexOf(c) >= 0; }
    add() { var a = this._g(); Array.prototype.forEach.call(arguments, function (c) { if (a.indexOf(c) < 0) a.push(c); }); this._s(a); }
    remove() { var r = Array.prototype.slice.call(arguments); this._s(this._g().filter(function (c) { return r.indexOf(c) < 0; })); }
    toggle(c, f) { var has = this.contains(c); if (f === undefined) f = !has; if (f) this.add(c); else this.remove(c); return f; }
    replace(a, b) { if (!this.contains(a)) return false; this.remove(a); this.add(b); return true; }
    item(i) { return this._g()[i] || null; }
    get length() { return this._g().length; }
    get value() { return this.e.getAttribute("class") || ""; }
    toString() { return this.value; }
    forEach(f) { this._g().forEach(f); }
    [Symbol.iterator]() { return this._g()[Symbol.iterator](); }
  }

  function parseStyle(s) {
    var m = {};
    String(s || "").split(";").forEach(function (d) { var i = d.indexOf(":"); if (i > 0) m[d.slice(0, i).trim().toLowerCase()] = d.slice(i + 1).trim(); });
    return m;
  }
  function styleOf(e) {
    var api = {
      getPropertyValue: function (k) { return parseStyle(e.getAttribute("style"))[k] || ""; },
      setProperty: function (k, v, pr) { var m = parseStyle(e.getAttribute("style")); if (v === "" || v == null) delete m[k]; else m[k] = v + (pr ? " !important" : ""); write(m); },
      removeProperty: function (k) { var m = parseStyle(e.getAttribute("style")), o = m[k] || ""; delete m[k]; write(m); return o; },
      get cssText() { return e.getAttribute("style") || ""; },
      set cssText(v) { e.setAttribute("style", v); },
    };
    function write(m) { e.setAttribute("style", Object.keys(m).map(function (k) { return k + ": " + m[k]; }).join("; ")); }
    return new Proxy(api, {
      get: function (t, k) { if (k in t) return t[k]; if (typeof k !== "string") return undefined; return t.getPropertyValue(kebab(k)); },
      set: function (t, k, v) { if (k === "cssText") { t.cssText = v; return true; } t.setProperty(kebab(String(k)), v == null ? "" : String(v)); return true; },
    });
  }

  var BOOL = { checked: 1, disabled: 1, selected: 1, hidden: 1, required: 1, readOnly: "readonly", multiple: 1, autofocus: 1, open: 1, async: 1, defer: 1, noValidate: "novalidate" };
  var STR = { id: "id", className: "class", title: "title", lang: "lang", dir: "dir", name: "name", alt: "alt", rel: "rel", target: "target", placeholder: "placeholder", htmlFor: "for", role: "role", method: "method", enctype: "enctype", min: "min", max: "max", step: "step", pattern: "pattern", accept: "accept", autocomplete: "autocomplete", charset: "charset", width: "width", height: "height", label: "label" };

  class Element extends Parent {
    constructor(tag) { super(1); this.localName = String(tag).toLowerCase(); this._a = []; }
    get tagName() { return this.localName.toUpperCase(); }
    get nodeName() { return this.tagName; }
    get attributes() { return list(this._a.map(function (a) { return { name: a[0], value: a[1], nodeName: a[0], nodeValue: a[1] }; })); }
    getAttribute(k) { k = String(k).toLowerCase(); for (var i = 0; i < this._a.length; i++) if (this._a[i][0] === k) return this._a[i][1]; return null; }
    setAttribute(k, v) {
      k = String(k).toLowerCase(); v = String(v);
      for (var i = 0; i < this._a.length; i++) if (this._a[i][0] === k) { this._a[i][1] = v; return; }
      this._a.push([k, v]);
    }
    removeAttribute(k) { k = String(k).toLowerCase(); this._a = this._a.filter(function (a) { return a[0] !== k; }); }
    hasAttribute(k) { return this.getAttribute(k) !== null; }
    hasAttributes() { return this._a.length > 0; }
    toggleAttribute(k, f) { var h = this.hasAttribute(k); if (f === undefined) f = !h; if (f) this.setAttribute(k, ""); else this.removeAttribute(k); return f; }
    getAttributeNS(_, k) { return this.getAttribute(k); }
    setAttributeNS(_, k, v) { this.setAttribute(k, v); }
    removeAttributeNS(_, k) { this.removeAttribute(k); }
    get classList() { return new ClassList(this); }
    get style() { return styleOf(this); }
    set style(v) { this.setAttribute("style", v); }
    get dataset() {
      var e = this;
      return new Proxy({}, {
        get: function (_, k) { return typeof k === "string" ? e.getAttribute("data-" + kebab(k)) ?? undefined : undefined; },
        set: function (_, k, v) { e.setAttribute("data-" + kebab(String(k)), v); return true; },
        deleteProperty: function (_, k) { e.removeAttribute("data-" + kebab(String(k))); return true; },
        has: function (_, k) { return e.hasAttribute("data-" + kebab(String(k))); },
        ownKeys: function () { return e._a.filter(function (a) { return a[0].indexOf("data-") === 0; }).map(function (a) { return camel(a[0].slice(5)); }); },
        getOwnPropertyDescriptor: function (_, k) { var v = e.getAttribute("data-" + kebab(String(k))); return v === null ? undefined : { value: v, enumerable: true, configurable: true, writable: true }; },
      });
    }
    get innerHTML() { return this.childNodes.map(ser).join(""); }
    set innerHTML(h) { this.replaceChildren(); var self = this; build(__parse(String(h), 1)).forEach(function (n) { self.appendChild(n); }); }
    get outerHTML() { return ser(this); }
    set outerHTML(h) { var p = this.parentNode; if (!p) return; var self = this; build(__parse(String(h), 1)).forEach(function (n) { p.insertBefore(n, self); }); p.removeChild(this); }
    get innerText() { return this.textContent; }
    set innerText(v) { this.textContent = v; }
    get outerText() { return this.textContent; }
    insertAdjacentHTML(pos, h) { var ns = build(__parse(String(h), 1)), self = this; ns.forEach(function (n) { ins(self, pos, n); }); if (pos.toLowerCase() === "afterbegin") { /* order kept by ins */ } }
    insertAdjacentElement(pos, n) { ins(this, pos, n); return n; }
    insertAdjacentText(pos, t) { ins(this, pos, document.createTextNode(t)); }
    matches(s) { return compile(s)(this); }
    webkitMatchesSelector(s) { return this.matches(s); }
    closest(s) { var m = compile(s), n = this; while (n && n.nodeType === 1) { if (m(n)) return n; n = n.parentNode; } return null; }
    get nextElementSibling() { var n = this.nextSibling; while (n && n.nodeType !== 1) n = n.nextSibling; return n; }
    get previousElementSibling() { var n = this.previousSibling; while (n && n.nodeType !== 1) n = n.previousSibling; return n; }
    getBoundingClientRect() { return { x: 0, y: 0, top: 0, left: 0, right: 100, bottom: 20, width: 100, height: 20 }; }
    getClientRects() { return [this.getBoundingClientRect()]; }
    get offsetWidth() { return 100; } get offsetHeight() { return 20; } get offsetTop() { return 0; } get offsetLeft() { return 0; }
    get clientWidth() { return 100; } get clientHeight() { return 20; } get scrollWidth() { return 100; } get scrollHeight() { return 20; }
    get offsetParent() { return this.parentNode; }
    focus() { document.activeElement = this; } blur() {} scrollIntoView() {} scrollTo() {} scroll() {} select() {}
    animate() { return { finished: Promise.resolve(), cancel: function () {}, play: function () {}, pause: function () {}, onfinish: null }; }
    attachShadow() { var f = document.createElement("ne-shadow"); this.insertBefore(f, this.firstChild); this.shadowRoot = f; return f; }
    get href() { var h = this.getAttribute("href"); return h == null ? "" : __join(location.href, h); }
    set href(v) { this.setAttribute("href", v); }
    get src() { var h = this.getAttribute("src"); return h == null ? "" : __join(location.href, h); }
    set src(v) { this.setAttribute("src", v); }
    get action() { return __join(location.href, this.getAttribute("action") || ""); }
    set action(v) { this.setAttribute("action", v); }
    get type() { var t = this.getAttribute("type"); if (t) return t.toLowerCase(); return this.localName === "button" ? "submit" : this.localName === "input" ? "text" : this.localName === "select" ? (this.multiple ? "select-multiple" : "select-one") : ""; }
    set type(v) { this.setAttribute("type", v); }
    get value() {
      var t = this.localName;
      if (t === "select") { var o = this.options.filter(function (o) { return o.selected; })[0] || this.options[0]; return o ? o.value : ""; }
      if (t === "option") { var v = this.getAttribute("value"); return v === null ? this.textContent.trim() : v; }
      if ("_v" in this) return this._v;
      if (t === "textarea") return this.textContent;
      var a = this.getAttribute("value"); return a === null ? (this.type === "checkbox" || this.type === "radio" ? "on" : "") : a;
    }
    set value(v) {
      v = v == null ? "" : String(v);
      if (this.localName === "select") { this.options.forEach(function (o) { o.selected = o.value === v; }); return; }
      this._v = v;
    }
    get defaultValue() { return this.getAttribute("value") || ""; }
    get options() { return list(all(this, function (e) { return e.localName === "option"; })); }
    get selectedIndex() { var o = this.options; for (var i = 0; i < o.length; i++) if (o[i].selected) return i; return o.length ? 0 : -1; }
    set selectedIndex(i) { this.options.forEach(function (o, j) { o.selected = i === j; }); }
    get selectedOptions() { return this.options.filter(function (o) { return o.selected; }); }
    get form() { var n = this.parentNode; while (n && n.localName !== "form") n = n.parentNode; if (!n && this.getAttribute("form")) n = document.getElementById(this.getAttribute("form")); return n || null; }
    get elements() { var e = all(this, function (x) { return /^(input|select|textarea|button|fieldset|output)$/.test(x.localName); }); e.namedItem = function (n) { return e.filter(function (x) { return x.name === n || x.id === n; })[0] || null; }; e.forEach(function (x) { if (x.name && !(x.name in e)) e[x.name] = x; }); return e; }
    get labels() { var id = this.id; return id ? document.querySelectorAll('label[for="' + id + '"]') : []; }
    get content() { if (this.localName !== "template") return this.getAttribute("content") || ""; return this._content || (this._content = document.createDocumentFragment()); }
    get tabIndex() { return +(this.getAttribute("tabindex") || -1); }
    set tabIndex(v) { this.setAttribute("tabindex", v); }
    get validity() { return { valid: true }; }
    checkValidity() { return true; } reportValidity() { return true; } setCustomValidity() {}
    reset() {}
    submit() { submitForm(this, null, false); }
    requestSubmit(b) { submitForm(this, b || null, true); }
    click() {
      var e = new Event("click", { bubbles: true, cancelable: true });
      var t = this.type;
      if (this.localName === "input" && (t === "checkbox" || t === "radio")) {
        var was = this.checked;
        if (t === "radio") { var nm = this.name, f = this.form || document; f.querySelectorAll('input[type="radio"]').forEach(function (r) { if (r.name === nm) r.checked = false; }); this.checked = true; }
        else this.checked = !was;
        if (!this.dispatchEvent(e)) { this.checked = was; return; }
        this.dispatchEvent(new Event("input", { bubbles: true })); this.dispatchEvent(new Event("change", { bubbles: true }));
        return;
      }
      if (!this.dispatchEvent(e)) return;
      var a = this.closest("a[href]");
      if (a) { var h = a.getAttribute("href"); if (h && !/^javascript:/i.test(h) && h[0] !== "#") navTo = __join(location.href, h); return; }
      if ((this.localName === "button" && t === "submit") || (this.localName === "input" && (t === "submit" || t === "image"))) { var fm = this.form; if (fm) submitForm(fm, this, true); }
    }
  }
  Object.keys(BOOL).forEach(function (k) {
    var a = BOOL[k] === 1 ? k.toLowerCase() : BOOL[k];
    Object.defineProperty(Element.prototype, k, {
      get: function () { if (k === "checked" && "_c" in this) return this._c; if (k === "selected" && "_s" in this) return this._s; return this.hasAttribute(a); },
      set: function (v) { if (k === "checked") { this._c = !!v; return; } if (k === "selected") { this._s = !!v; return; } if (v) this.setAttribute(a, ""); else this.removeAttribute(a); },
    });
  });
  Object.keys(STR).forEach(function (k) {
    Object.defineProperty(Element.prototype, k, {
      get: function () { var v = this.getAttribute(STR[k]); return v === null ? "" : v; },
      set: function (v) { this.setAttribute(STR[k], v); },
    });
  });

  function ins(el, pos, n) {
    switch (String(pos).toLowerCase()) {
      case "beforebegin": if (el.parentNode) el.parentNode.insertBefore(n, el); break;
      case "afterbegin": el._ab = el._ab && el._ab.parentNode === el ? el._ab : el.firstChild; el.insertBefore(n, el._ab); el._ab = n.nextSibling; break;
      case "beforeend": el.appendChild(n); break;
      case "afterend": if (el.parentNode) el.parentNode.insertBefore(n, el.nextSibling); break;
    }
  }

  function submitForm(form, submitter, events) {
    if (events) {
      var e = new Event("submit", { bubbles: true, cancelable: true }); e.submitter = submitter;
      if (!form.dispatchEvent(e)) return;
    }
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
  var cache = {};
  function compile(sel) {
    sel = String(sel).trim();
    if (cache[sel]) return cache[sel];
    var groups = splitTop(sel, ",").map(function (g) { return parseComplex(g.trim()); });
    var f = function (e) { for (var i = 0; i < groups.length; i++) if (matchComplex(groups[i], e, groups[i].length - 1)) return true; return false; };
    return (cache[sel] = f);
  }
  function splitTop(s, ch) {
    var out = [], depth = 0, q = null, cur = "";
    for (var i = 0; i < s.length; i++) {
      var c = s[i];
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
  function parseComplex(s) {
    // returns [{c: combinator, m: compound-matcher}] left to right
    var parts = [], comb = " ", buf = "", depth = 0, q = null;
    function push() { if (buf.trim()) { parts.push({ c: comb, m: compound(buf.trim()) }); comb = " "; } buf = ""; }
    for (var i = 0; i < s.length; i++) {
      var c = s[i];
      if (q) { buf += c; if (c === q) q = null; continue; }
      if (c === '"' || c === "'") { q = c; buf += c; continue; }
      if (c === "(" || c === "[") depth++;
      if (c === ")" || c === "]") depth--;
      if (depth === 0 && (c === ">" || c === "+" || c === "~")) { push(); comb = c; continue; }
      if (depth === 0 && /\s/.test(c)) { push(); continue; }
      buf += c;
    }
    push();
    return parts;
  }
  function compound(s) {
    var tests = [], re = /^(\*|[\w-]+)|#([\w-]+)|\.([\w-]+)|\[\s*([\w:-]+)\s*(?:([~|^$*]?=)\s*(?:"([^"]*)"|'([^']*)'|([^\]\s]*))\s*(i)?)?\s*\]|:(:?[\w-]+)(?:\((.*)\))?/y, m;
    var i = 0;
    while (i < s.length) {
      re.lastIndex = i; m = re.exec(s);
      if (!m) return function () { return false; };
      i = re.lastIndex;
      if (m[1] && m[1] !== "*") { var tg = m[1].toLowerCase(); tests.push(function (e) { return e.localName === tg; }); }
      else if (m[2]) { var id = m[2]; tests.push(function (e) { return e.getAttribute("id") === id; }); }
      else if (m[3]) { var cl = m[3]; tests.push(function (e) { return (" " + (e.getAttribute("class") || "").replace(/\s+/g, " ") + " ").indexOf(" " + cl + " ") >= 0; }); }
      else if (m[4]) tests.push(attrTest(m[4].toLowerCase(), m[5], m[6] ?? m[7] ?? m[8], m[9]));
      else if (m[10]) tests.push(pseudo(m[10].toLowerCase(), m[11]));
    }
    return function (e) { for (var j = 0; j < tests.length; j++) if (!tests[j](e)) return false; return true; };
  }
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
  function pseudo(p, arg) {
    switch (p) {
      case "not": { var f = compile(arg); return function (e) { return !f(e); }; }
      case "is": case "where": case "matches": { var g = compile(arg); return g; }
      case "has": { var h = compile(arg.replace(/^\s*>/, "")); return function (e) { return !!all(e, h).length; }; }
      case "first-child": return function (e) { return !e.previousElementSibling; };
      case "last-child": return function (e) { return !e.nextElementSibling; };
      case "only-child": return function (e) { return !e.previousElementSibling && !e.nextElementSibling; };
      case "nth-child": return function (e) { return e.parentNode && nth(arg, elems(e.parentNode).indexOf(e) + 1); };
      case "nth-last-child": return function (e) { var s = e.parentNode ? elems(e.parentNode) : [e]; return nth(arg, s.length - s.indexOf(e)); };
      case "first-of-type": return function (e) { return !e.parentNode || elems(e.parentNode).filter(function (x) { return x.localName === e.localName; })[0] === e; };
      case "last-of-type": return function (e) { var s = e.parentNode ? elems(e.parentNode).filter(function (x) { return x.localName === e.localName; }) : [e]; return s[s.length - 1] === e; };
      case "nth-of-type": return function (e) { var s = e.parentNode ? elems(e.parentNode).filter(function (x) { return x.localName === e.localName; }) : [e]; return nth(arg, s.indexOf(e) + 1); };
      case "checked": return function (e) { return !!(e.checked || e.selected); };
      case "disabled": return function (e) { return !!e.disabled; };
      case "enabled": return function (e) { return !e.disabled; };
      case "empty": return function (e) { return !e.childNodes.length; };
      case "root": return function (e) { return e === document.documentElement; };
      case "scope": return function () { return true; };
      case "link": case "any-link": return function (e) { return e.localName === "a" && e.hasAttribute("href"); };
      default: return function () { return false; }; // hover, focus, visited...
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
  function build(tree) {
    return JSON.parse(tree).map(mk);
  }
  function mk(t) {
    if (typeof t === "string") return new Text(t);
    if (t.c !== undefined) return new Comment(t.c);
    var e = document.createElement(t[0]);
    e._a = t[1];
    // template children live in .content, outside the live tree, as in a browser
    var host = t[0] === "template" ? e.content : e;
    t[2].forEach(function (c) { var n = mk(c); n.parentNode = host; host.childNodes.push(n); });
    return e;
  }
  function ser(n) {
    if (n.nodeType === 3) return n.parentNode && RAW.test(n.parentNode.localName) ? n.data : esc(n.data);
    if (n.nodeType === 8) return "<!--" + n.data + "-->";
    if (n.nodeType === 11) return n.childNodes.map(ser).join("");
    var s = "<" + n.localName;
    n._a.forEach(function (a) { if (a[0] !== "data-ne-id") s += " " + a[0] + '="' + esc(a[1], true) + '"'; });
    if (G.__marking) {
      s += ' data-ne-id="' + n._id + '"';
      var t = n.localName;
      if (t === "input" || t === "textarea" || t === "select" || t === "option") {
        if ("_v" in n && t !== "option") s += ' data-ne-value="' + esc(n._v, true) + '"';
        if ("_c" in n) s += n._c ? " data-ne-checked" : " data-ne-unchecked";
        if ("_s" in n) s += n._s ? " data-ne-selected" : " data-ne-unselected";
      }
      if (n._l && n._l.click || typeof n.onclick === "function" || n.getAttribute("onclick") !== null) s += " data-ne-click";
    }
    s += ">";
    if (VOID.test(n.localName)) return s;
    var kids = n.localName === "template" && n._content ? n._content.childNodes : n.childNodes;
    return s + kids.map(ser).join("") + "</" + n.localName + ">";
  }

  // ---------------- document ----------------
  class Document extends Parent {
    constructor() { super(9); this.readyState = "loading"; this.currentScript = null; this.activeElement = null; }
    get nodeName() { return "#document"; }
    get documentElement() { return elems(this)[0] || null; }
    get head() { return this.querySelector("head"); }
    get body() { return this.querySelector("body"); }
    get title() { var t = this.querySelector("title"); return t ? t.textContent : ""; }
    set title(v) { var t = this.querySelector("title"); if (!t) { t = this.createElement("title"); if (this.head) this.head.appendChild(t); } t.textContent = v; }
    get location() { return location; } set location(v) { location.href = v; }
    get URL() { return location.href; } get documentURI() { return location.href; }
    get domain() { return location.hostname; } get referrer() { return ""; }
    get cookie() { return __cookie(null); } set cookie(v) { __cookie(String(v)); }
    get defaultView() { return G; }
    get forms() { return this.getElementsByTagName("form"); }
    get images() { return this.getElementsByTagName("img"); }
    get links() { return this.querySelectorAll("a[href],area[href]"); }
    get scripts() { return this.getElementsByTagName("script"); }
    get hidden() { return false; } get visibilityState() { return "visible"; }
    get characterSet() { return "UTF-8"; } get compatMode() { return "CSS1Compat"; } get contentType() { return "text/html"; }
    get fonts() { return { ready: Promise.resolve(), add: function () {}, load: function () { return Promise.resolve([]); }, check: function () { return true; } }; }
    getElementById(id) { var r = null; id = String(id); walk(this, function (e) { if (e.getAttribute("id") === id) { r = e; return true; } }); return r; }
    createElement(t) { var e = new Element(t); return e; }
    createElementNS(_, t) { return this.createElement(t); }
    createTextNode(d) { return new Text(d); }
    createComment(d) { return new Comment(d); }
    createDocumentFragment() { return new DocumentFragment(); }
    createEvent() { return new Event(""); }
    createRange() { return { selectNodeContents: function () {}, setStart: function () {}, setEnd: function () {}, collapse: function () {}, createContextualFragment: function (h) { var f = new DocumentFragment(); build(__parse(String(h), 1)).forEach(function (n) { f.appendChild(n); }); return f; }, getBoundingClientRect: function () { return { top: 0, left: 0, width: 0, height: 0 }; } }; }
    createTreeWalker(root) { var a = []; (function w(n) { n.childNodes.forEach(function (c) { a.push(c); w(c); }); })(root); var i = -1; return { currentNode: root, nextNode: function () { i++; this.currentNode = a[i] || null; return this.currentNode; } }; }
    importNode(n, d) { return n.cloneNode(d); }
    adoptNode(n) { if (n.parentNode) n.parentNode.removeChild(n); return n; }
    hasFocus() { return true; }
    evaluate() { return { snapshotLength: 0, snapshotItem: function () { return null; }, iterateNext: function () { return null; }, singleNodeValue: null }; }
    getSelection() { return { toString: function () { return ""; }, removeAllRanges: function () {}, addRange: function () {}, rangeCount: 0 }; }
    execCommand() { return false; }
    write() {
      var h = Array.prototype.join.call(arguments, ""), s = this.currentScript, ns = build(__parse(h, 1));
      var p = s && s.parentNode ? s.parentNode : this.body || this.documentElement, ref = s && s.parentNode ? s.nextSibling : null;
      ns.forEach(function (n) { p.insertBefore(n, ref); });
    }
    writeln() { this.write(Array.prototype.join.call(arguments, "") + "\n"); }
    open() { return this; } close() {}
    get implementation() { return { createHTMLDocument: function () { return document; }, hasFeature: function () { return true; } }; }
  }
  var document = new Document();

  // ---------------- window ----------------
  var loc = { href: __url };
  function parts() { return JSON.parse(__urlparts(loc.href)); }
  var location = {
    get href() { return loc.href; }, set href(v) { navTo = __join(loc.href, String(v)); },
    assign: function (v) { navTo = __join(loc.href, String(v)); }, replace: function (v) { navTo = __join(loc.href, String(v)); },
    reload: function () {}, toString: function () { return loc.href; },
    get protocol() { return parts().protocol; }, get host() { return parts().host; }, get hostname() { return parts().hostname; },
    get port() { return parts().port; }, get pathname() { return parts().pathname; }, get search() { return parts().search; },
    get hash() { return parts().hash; }, set hash(v) { loc.href = loc.href.split("#")[0] + "#" + String(v).replace(/^#/, ""); },
    get origin() { return parts().origin; },
  };
  function Storage() { var d = {}; return { getItem: function (k) { return k in d ? d[k] : null; }, setItem: function (k, v) { d[k] = String(v); }, removeItem: function (k) { delete d[k]; }, clear: function () { d = {}; }, key: function (i) { return Object.keys(d)[i] || null; }, get length() { return Object.keys(d).length; } }; }

  function addTimer(f, ms, args, rep) {
    if (typeof f === "string") { var code = f; f = function () { (0, eval)(code); }; }
    if (typeof f !== "function") return 0;
    var id = ++timerSeq;
    timers.push({ id: id, f: f, at: CLOCK + Math.max(0, +ms || 0), ms: Math.max(4, +ms || 0), args: args, rep: rep });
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
    [Symbol.iterator]() { return this.entries(); }
  }
  class Response {
    constructor(body, o) { o = o || {}; this._b = body == null ? "" : String(body); this.status = o.status || 200; this.ok = this.status >= 200 && this.status < 300; this.headers = new Headers(o.headers); this.url = o.url || ""; this.statusText = ""; this.redirected = false; this.type = "basic"; }
    text() { return Promise.resolve(this._b); }
    json() { var b = this._b; return new Promise(function (r, j) { try { r(JSON.parse(b)); } catch (e) { j(e); } }); }
    blob() { return Promise.resolve({ size: this._b.length, type: "", text: function () { return Promise.resolve(""); } }); }
    arrayBuffer() { return Promise.resolve(new ArrayBuffer(0)); }
    clone() { return new Response(this._b, { status: this.status, headers: this.headers }); }
  }
  function bodyStr(b) {
    if (b == null) return "";
    if (typeof b === "string") return b;
    if (b instanceof URLSearchParams) return b.toString();
    if (b instanceof FormData) return b._p.map(function (p) { return encodeURIComponent(p[0]) + "=" + encodeURIComponent(p[1]); }).join("&");
    return String(b);
  }
  function hostFetch(method, url, body, headers) {
    var r = JSON.parse(__fetch(method, __join(loc.href, String(url)), bodyStr(body), JSON.stringify(headers || {})));
    return r;
  }
  function fetch(input, init) {
    init = init || {};
    var url = typeof input === "string" ? input : input && input.url ? input.url : String(input);
    var h = init.headers ? new Headers(init.headers).m : {};
    return new Promise(function (res, rej) {
      var r = hostFetch((init.method || "GET").toUpperCase(), url, init.body, h);
      if (r.error) rej(new TypeError("Failed to fetch")); else res(new Response(r.body, { status: r.status, headers: { "content-type": r.ctype }, url: r.url }));
    });
  }
  class XMLHttpRequest extends Target {
    constructor() { super(); this.readyState = 0; this.status = 0; this.responseText = ""; this.response = ""; this.responseType = ""; this._h = {}; this.upload = new Target(); this.withCredentials = false; this.timeout = 0; this.responseURL = ""; this.statusText = ""; }
    open(m, u) { this._m = m; this._u = u; this.readyState = 1; }
    setRequestHeader(k, v) { this._h[k] = v; }
    getResponseHeader(k) { return String(k).toLowerCase() === "content-type" ? this._ct || null : null; }
    getAllResponseHeaders() { return this._ct ? "content-type: " + this._ct + "\r\n" : ""; }
    overrideMimeType() {}
    abort() {}
    send(b) {
      var x = this;
      setTimeout(function () {
        var r = hostFetch(String(x._m || "GET").toUpperCase(), x._u, b, x._h);
        x.readyState = 4; x.status = r.error ? 0 : r.status; x._ct = r.ctype; x.responseText = r.body || ""; x.responseURL = r.url || ""; x.statusText = r.error ? "" : "OK";
        x.response = x.responseType === "json" ? (function () { try { return JSON.parse(x.responseText); } catch (e) { return null; } })() : x.responseText;
        var ev = function (t) { var e = new Event(t); e.target = x; x._fire(e); };
        ev("readystatechange"); ev(r.error ? "error" : "load"); ev("loadend");
      }, 0);
    }
  }
  class URLSearchParams {
    constructor(s) {
      this._p = [];
      var self = this;
      if (s && typeof s === "object") { (Array.isArray(s) ? s : Object.keys(s).map(function (k) { return [k, s[k]]; })).forEach(function (p) { self._p.push([String(p[0]), String(p[1])]); }); return; }
      String(s || "").replace(/^\?/, "").split("&").forEach(function (kv) { if (!kv) return; var i = kv.indexOf("="), d = function (x) { try { return decodeURIComponent(x.replace(/\+/g, " ")); } catch (e) { return x; } }; self._p.push(i < 0 ? [d(kv), ""] : [d(kv.slice(0, i)), d(kv.slice(i + 1))]); });
    }
    get(k) { var p = this._p.filter(function (x) { return x[0] === k; })[0]; return p ? p[1] : null; }
    getAll(k) { return this._p.filter(function (x) { return x[0] === k; }).map(function (x) { return x[1]; }); }
    has(k) { return this.get(k) !== null; }
    set(k, v) { this.delete(k); this._p.push([k, String(v)]); }
    append(k, v) { this._p.push([k, String(v)]); }
    delete(k) { this._p = this._p.filter(function (x) { return x[0] !== k; }); }
    forEach(f) { this._p.forEach(function (p) { f(p[1], p[0]); }); }
    entries() { return this._p.slice()[Symbol.iterator](); }
    keys() { return this._p.map(function (p) { return p[0]; })[Symbol.iterator](); }
    values() { return this._p.map(function (p) { return p[1]; })[Symbol.iterator](); }
    [Symbol.iterator]() { return this.entries(); }
    toString() { return this._p.map(function (p) { return encodeURIComponent(p[0]) + "=" + encodeURIComponent(p[1]); }).join("&"); }
  }
  class FormData {
    constructor(f) { this._p = f && f.elements ? formPairs(f, null) : []; }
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
  class URL {
    constructor(u, base) {
      var full = base !== undefined ? __join(String(base), String(u)) : String(u);
      var p = JSON.parse(__urlparts(full));
      if (p.error) throw new TypeError("Invalid URL: " + u);
      Object.assign(this, p);
      this.searchParams = new URLSearchParams(p.search);
    }
    get href() { var q = this.searchParams.toString(); return this.protocol + "//" + this.host + this.pathname + (q ? "?" + q : "") + this.hash; }
    toString() { return this.href; } toJSON() { return this.href; }
    static createObjectURL() { return "blob:nakedeye"; } static revokeObjectURL() {}
  }
  function Obs(cb) { return { observe: function (el) { if (cb && el) addTimer(function () { cb([{ target: el, isIntersecting: true, intersectionRatio: 1, boundingClientRect: el.getBoundingClientRect(), contentRect: el.getBoundingClientRect() }], this); }, 0, [], false); }, unobserve: function () {}, disconnect: function () {}, takeRecords: function () { return []; } }; }
  function b64e(s) {
    var c = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/", o = ""; s = String(s);
    for (var i = 0; i < s.length; i += 3) {
      var a = s.charCodeAt(i) & 255, b = s.charCodeAt(i + 1), d = s.charCodeAt(i + 2);
      o += c[a >> 2] + c[((a & 3) << 4) | (isNaN(b) ? 0 : (b & 255) >> 4)] + (isNaN(b) ? "=" : c[((b & 15) << 2) | (isNaN(d) ? 0 : (d & 255) >> 6)]) + (isNaN(d) ? "=" : c[d & 63]);
    }
    return o;
  }
  function b64d(s) {
    var c = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/", o = "", bits = 0, n = 0; s = String(s).replace(/[^A-Za-z0-9+/]/g, "");
    for (var i = 0; i < s.length; i++) { bits = (bits << 6) | c.indexOf(s[i]); n += 6; if (n >= 8) { n -= 8; o += String.fromCharCode((bits >> n) & 255); } }
    return o;
  }

  var W = {
    window: G, self: G, top: G, parent: G, frames: G, globalThis: G, document: document, location: location,
    navigator: { userAgent: __ua, language: "en-US", languages: ["en-US", "en"], platform: "Linux x86_64", cookieEnabled: true, onLine: true, webdriver: false, hardwareConcurrency: 4, maxTouchPoints: 0, vendor: "", doNotTrack: "1", sendBeacon: function () { return true; }, clipboard: { writeText: function () { return Promise.resolve(); } }, serviceWorker: undefined, userAgentData: undefined },
    screen: { width: 1280, height: 800, availWidth: 1280, availHeight: 800, colorDepth: 24, orientation: { type: "landscape-primary" } },
    innerWidth: 1280, innerHeight: 800, outerWidth: 1280, outerHeight: 800, devicePixelRatio: 1, scrollX: 0, scrollY: 0, pageXOffset: 0, pageYOffset: 0, name: "", closed: false, isSecureContext: true, origin: "",
    history: { length: 1, state: null, pushState: function (s, t, u) { this.state = s; if (u != null) loc.href = __join(loc.href, String(u)); }, replaceState: function (s, t, u) { this.state = s; if (u != null) loc.href = __join(loc.href, String(u)); }, back: function () {}, forward: function () {}, go: function () {}, scrollRestoration: "auto" },
    localStorage: Storage(), sessionStorage: Storage(),
    Node: Node, Element: Element, HTMLElement: Element, ShadowRoot: DocumentFragment, NodeList: Array, HTMLCollection: Array, DOMParser: function () { this.parseFromString = function (h) { var d = new Document(); var html = document.createElement("html"); build(__parse(String(h), 1)).forEach(function (n) { html.appendChild(n); }); html.parentNode = d; d.childNodes = [html]; return d; }; }, SVGElement: Element, HTMLDocument: Document, Document: Document, DocumentFragment: DocumentFragment, Text: Text, Comment: Comment, CharacterData: Node, EventTarget: Target,
    Event: Event, CustomEvent: CustomEvent, UIEvent: Event, MouseEvent: Event, KeyboardEvent: Event, FocusEvent: Event, InputEvent: Event, PointerEvent: Event, PopStateEvent: Event, HashChangeEvent: Event, ErrorEvent: Event, MessageEvent: Event, ProgressEvent: Event,
    Headers: Headers, Response: Response, Request: function (u, i) { this.url = u; Object.assign(this, i || {}); }, fetch: fetch, XMLHttpRequest: XMLHttpRequest,
    URL: URL, URLSearchParams: URLSearchParams, FormData: FormData, Blob: function (p) { this.size = (p || []).join("").length; }, File: function () {}, FileReader: function () {}, AbortController: function () { this.signal = { aborted: false, addEventListener: function () {} }; this.abort = function () {}; },
    setTimeout: function (f, ms) { return addTimer(f, ms, Array.prototype.slice.call(arguments, 2), false); },
    setInterval: function (f, ms) { return addTimer(f, ms, Array.prototype.slice.call(arguments, 2), true); },
    clearTimeout: clearTimer, clearInterval: clearTimer,
    requestAnimationFrame: function (f) { return addTimer(function () { f(CLOCK); }, 16, [], false); }, cancelAnimationFrame: clearTimer,
    requestIdleCallback: function (f) { return addTimer(function () { f({ didTimeout: false, timeRemaining: function () { return 50; } }); }, 1, [], false); }, cancelIdleCallback: clearTimer,
    queueMicrotask: function (f) { Promise.resolve().then(f); },
    setImmediate: function (f) { return addTimer(f, 0, [], false); },
    getComputedStyle: function (e) { var m = e && e.getAttribute ? parseStyle(e.getAttribute("style")) : {}; return new Proxy({ getPropertyValue: function (k) { return m[k] || ""; } }, { get: function (t, k) { if (k in t) return t[k]; if (k === "display") return m.display || "block"; if (k === "visibility") return m.visibility || "visible"; return typeof k === "string" ? m[kebab(k)] || "" : undefined; } }); },
    matchMedia: function (q) { var w = /max-width:\s*(\d+)/.exec(q), mn = /min-width:\s*(\d+)/.exec(q); var r = w ? 1280 <= +w[1] : mn ? 1280 >= +mn[1] : /prefers-color-scheme:\s*light|screen|all/.test(q) && !/reduce|dark|print/.test(q); return { matches: !!r, media: q, addListener: function () {}, removeListener: function () {}, addEventListener: function () {}, removeEventListener: function () {}, onchange: null }; },
    IntersectionObserver: function (cb) { return Obs(cb); }, ResizeObserver: function (cb) { return Obs(null); }, MutationObserver: function () { return { observe: function () {}, disconnect: function () {}, takeRecords: function () { return []; } }; }, PerformanceObserver: function () { return { observe: function () {}, disconnect: function () {} }; },
    customElements: { define: function () {}, get: function () { return undefined; }, whenDefined: function () { return Promise.resolve(); } },
    performance: { now: function () { return CLOCK; }, mark: function () {}, measure: function () {}, getEntriesByType: function () { return []; }, getEntriesByName: function () { return []; }, timing: { navigationStart: NOW }, timeOrigin: NOW },
    crypto: { getRandomValues: function (a) { for (var i = 0; i < a.length; i++) a[i] = Math.floor(Math.random() * 256); return a; }, randomUUID: function () { return "10000000-1000-4000-8000-100000000000".replace(/[018]/g, function (c) { return (c ^ (Math.random() * 16) >> (c / 4)).toString(16); }); } },
    btoa: b64e, atob: b64d,
    alert: function (m) { dialogs.push("alert: " + m); }, confirm: function (m) { dialogs.push("confirm: " + m); return true; }, prompt: function (m) { dialogs.push("prompt: " + m); return null; },
    open: function (u) { if (u) navTo = __join(loc.href, String(u)); return null; }, close: function () {}, print: function () {}, focus: function () {}, blur: function () {}, stop: function () {},
    scrollTo: function () {}, scrollBy: function () {}, scroll: function () {}, postMessage: function () {}, getSelection: function () { return document.getSelection(); },
    console: { log: function () {}, info: function () {}, warn: function () {}, error: function () {}, debug: function () {}, trace: function () {}, dir: function () {}, table: function () {}, group: function () {}, groupEnd: function () {}, groupCollapsed: function () {}, time: function () {}, timeEnd: function () {}, assert: function () {}, count: function () {} },
    Image: function () { return document.createElement("img"); }, Option: function (t, v) { var o = document.createElement("option"); o.textContent = t || ""; if (v !== undefined) o.setAttribute("value", v); return o; },
    XPathEvaluator: function () { this.evaluate = function () { return { snapshotLength: 0, snapshotItem: function () { return null; }, iterateNext: function () { return null; } }; }; this.createExpression = function () { return { evaluate: this.evaluate }; }; },
    XPathResult: { ORDERED_NODE_SNAPSHOT_TYPE: 7, FIRST_ORDERED_NODE_TYPE: 9, ANY_TYPE: 0 },
    NodeFilter: { SHOW_ALL: -1, SHOW_ELEMENT: 1, SHOW_TEXT: 4, FILTER_ACCEPT: 1, FILTER_REJECT: 2, FILTER_SKIP: 3 },
    CSS: { supports: function () { return false; }, escape: function (s) { return String(s).replace(/([^\w-])/g, "\\$1"); } },
    TextEncoder: function () { this.encode = function (s) { return new Uint8Array(unescape(encodeURIComponent(s)).split("").map(function (c) { return c.charCodeAt(0); })); }; },
    TextDecoder: function () { this.decode = function (a) { try { return decodeURIComponent(escape(String.fromCharCode.apply(null, a || []))); } catch (e) { return ""; } }; },
  };
  "Anchor Area Audio Base Body BR Button Canvas Data DataList Details Dialog Div DList Embed FieldSet Form Frame FrameSet Head Heading HR Html IFrame Image Input Label Legend LI Link Map Media Menu Meta Meter Mod Object OList OptGroup Option Output Paragraph Param Picture Pre Progress Quote Script Select Slot Source Span Style Table TableCaption TableCell TableCol TableRow TableSection Template TextArea Time Title Track UList Unknown Video".split(" ").forEach(function (n) { W["HTML" + n + "Element"] = Element; });
  W.SVGSVGElement = Element; W.SVGGraphicsElement = Element; W.MathMLElement = Element; W.CharacterData = Node; W.Attr = Object; W.Range = Object; W.Selection = Object; W.Window = Object; W.Location = Object; W.Storage = Object; W.History = Object; W.Navigator = Object; W.Screen = Object;
  Object.keys(W).forEach(function (k) { try { G[k] = W[k]; } catch (e) {} });
  Target.prototype.constructor; // window events: give the global object the listener methods
  ["addEventListener", "removeEventListener", "dispatchEvent", "_fire"].forEach(function (k) { G[k] = Target.prototype[k]; });
  G.Date = (function (D) {
    function ND(a, b, c, d, e, f, g) { if (!(this instanceof ND)) return new D(NOW + CLOCK).toString(); if (arguments.length === 0) return new D(NOW + CLOCK); return new (Function.prototype.bind.apply(D, [null].concat(Array.prototype.slice.call(arguments))))(); }
    ND.prototype = D.prototype; ND.now = function () { return NOW + CLOCK; }; ND.parse = D.parse; ND.UTC = D.UTC;
    return ND;
  })(Date);

  // ---------------- host entry points ----------------
  G.__load = function (tree) {
    var nodes = build(tree), html = nodes.filter(function (n) { return n.localName === "html"; })[0];
    if (!html) { html = document.createElement("html"); nodes.forEach(function (n) { html.appendChild(n); }); }
    html.parentNode = document; document.childNodes = [html];
    // like a real browser: there is always a head and a body
    var head = elems(html).filter(function (e) { return e.localName === "head"; })[0];
    var body = elems(html).filter(function (e) { return e.localName === "body"; })[0];
    if (!head) { head = document.createElement("head"); html.insertBefore(head, html.firstChild); }
    if (!body) {
      body = document.createElement("body");
      html.childNodes.slice().forEach(function (n) {
        if (n === head) return;
        if (n.nodeType === 1 && /^(meta|link|title|base)$/.test(n.localName)) head.appendChild(n); else body.appendChild(n);
      });
      html.appendChild(body);
    }
  };
  G.__scripts = function () {
    // classic scripts in document order: [id, src|null, code|null]
    return JSON.stringify(document.getElementsByTagName("script").filter(function (s) {
      var t = (s.getAttribute("type") || "").toLowerCase();
      return (!t || /javascript|ecmascript|^module$/.test(t)) && !s.hasAttribute("nomodule");
    }).map(function (s) { return [s._id, s.getAttribute("src"), s.getAttribute("src") ? null : s.textContent, (s.getAttribute("type") || "").toLowerCase() === "module"]; }));
  };
  G.__byId = function (id) { var r = null; if (document._id === id) return document; walk(document, function (e) { if (e._id === id) { r = e; return true; } }); return r; };
  G.__begin = function (id) { document.currentScript = __byId(id); };
  G.__ready = function () {
    document.currentScript = null;
    document.readyState = "interactive";
    document.dispatchEvent(new Event("DOMContentLoaded", { bubbles: true }));
    document.readyState = "complete";
    document.dispatchEvent(new Event("readystatechange"));
    G._fire(new Event("load"));
    if (document.body) document.body._fire(new Event("load"));
    G._fire(new Event("pageshow"));
  };
  // run the earliest timer due by `limit` virtual ms; returns 1 if one ran
  G.__tick = function (limit) {
    if (!timers.length) return 0;
    var best = 0;
    for (var i = 1; i < timers.length; i++) if (timers[i].at < timers[best].at) best = i;
    var t = timers[best];
    if (t.at > limit) return 0;
    CLOCK = Math.max(CLOCK, t.at);
    if (t.rep) t.at = CLOCK + t.ms; else timers.splice(best, 1);
    try { t.f.apply(G, t.args); } catch (x) { errors.push(errText(x)); }
    return 1;
  };
  G.__html = function () { G.__marking = 1; var h = "<!DOCTYPE html>" + ser(document.documentElement); G.__marking = 0; return h; };
  G.__nav = function () { var n = navTo; navTo = null; return n === null ? "" : JSON.stringify(n); };
  G.__dialogs = function () { var d = dialogs; dialogs = []; return JSON.stringify(d); };
  G.__errors = function () { var e = errors; errors = []; return JSON.stringify(e); };
  G.__err = function (x) { errors.push(String(x)); };
  G.__click = function (id) { var e = __byId(id); if (!e) return 0; e.click(); return 1; };
  G.__set = function (id, v, kind) {
    var e = __byId(id); if (!e) return 0;
    if (kind === "check") e.checked = v === "true"; else e.value = v;
    e.dispatchEvent(new Event("input", { bubbles: true })); e.dispatchEvent(new Event("change", { bubbles: true }));
    return 1;
  };
  G.__submit = function (id, subId) { var f = __byId(id); if (!f) return 0; submitForm(f, subId ? __byId(subId) : null, true); return 1; };
  G.__key = function (id, k) { var e = __byId(id); if (!e) return 0; e.dispatchEvent(new Event("keydown", { bubbles: true, cancelable: true, key: k })); e.dispatchEvent(new Event("keyup", { bubbles: true, key: k })); return 1; };
  G.__setUrl = function (u) { loc.href = u; };
})();
