//! The parts of the page model (dom.js) that pages need by the thousand, done outside the interpreter:
//! making the nodes of a parsed page, finding elements, and how far up one goes. As loops in
//! JavaScript they took a quarter of all the time on heavy pages.
use nakedeye::page::{Doc, shadow_root};
use rquickjs::qjs::*;
use rquickjs::{Array, Ctx};
use std::collections::HashMap;
use std::ffi::c_int;
use std::ptr::null_mut;

/// What dom.js keeps on its nodes: children, kind, tag, class (as a number), id, attributes, parent,
/// number, place among its siblings, text, what a <template> holds, whether a script has run.
const NAMES: [&str; 12] = ["childNodes", "nodeType", "localName", "_k", "_n", "_a", "parentNode", "_id", "_i", "_d", "_content", "_started"];

fn atom(c: *mut JSContext, s: &str) -> JSAtom {
    unsafe { JS_NewAtomLen(c, s.as_ptr().cast(), s.len() as _) }
}

/// Makes nodes the way dom.js would. kit, from there: the prototypes of an html element, a text, a comment
/// and a fragment, those of single tags, the children of a text, what to call to number a class, to note an
/// id and to tie a shadow root to its element, the prototype of a part of a drawing, and those of its tags.
struct Maker<'a> {
    c: *mut JSContext,
    names: [JSAtom; NAMES.len()],
    kit: [JSValue; 12],
    id: i32,
    base: i32,
    piece: bool,
    doc: &'a Doc,
    classes: HashMap<&'a str, i32>,
}

impl<'a> Maker<'a> {
    fn put(&self, o: JSValue, name: usize, v: JSValue) {
        unsafe { JS_DefinePropertyValue(self.c, o, self.names[name], v, (JS_PROP_CONFIGURABLE | JS_PROP_WRITABLE | JS_PROP_ENUMERABLE) as c_int) };
    }
    fn int(v: i32) -> JSValue {
        JS_MKVAL(JS_TAG_INT, v)
    }
    fn text(&self, s: &str) -> JSValue {
        unsafe { JS_NewStringLen(self.c, s.as_ptr().cast(), s.len() as _) }
    }
    /// (names come back again and again: these are shared)
    fn name(&self, s: &str) -> JSValue {
        let a = atom(self.c, s);
        unsafe {
            let v = JS_AtomToString(self.c, a);
            JS_FreeAtom(self.c, a);
            v
        }
    }
    fn list(&self, v: &[JSValue]) -> JSValue {
        unsafe { JS_NewArrayFrom(self.c, v.len() as c_int, v.as_ptr()) }
    }
    fn call(&self, which: usize, args: &mut [JSValue]) -> JSValue {
        unsafe { JS_Call(self.c, self.kit[which], JS_UNDEFINED, args.len() as c_int, args.as_mut_ptr()) }
    }
    /// i: which node of the document it is, if any. A page's nodes are numbered by that, so that what was
    /// read before its scripts ran is found again after.
    fn node(&mut self, i: Option<usize>, kind: i32, like: JSValue, parent: JSValue, place: usize) -> JSValue {
        let o = unsafe { JS_NewObjectProto(self.c, like) };
        let id = match i {
            Some(i) if !self.piece => self.base + i as i32,
            _ => {
                self.id += 1;
                self.id
            }
        };
        self.put(o, 1, Self::int(kind));
        self.put(o, 6, unsafe { JS_DupValue(self.c, parent) });
        self.put(o, 7, Self::int(id));
        self.put(o, 8, Self::int(place as i32));
        o
    }
    fn letters(&mut self, i: Option<usize>, kind: i32, s: &str, parent: JSValue, place: usize) -> JSValue {
        let o = self.node(i, kind, self.kit[if kind == 3 { 1 } else { 2 }], parent, place);
        self.put(o, 0, unsafe { JS_DupValue(self.c, self.kit[5]) });
        self.put(o, 9, self.text(s));
        o
    }
    /// (markup that scripts add makes no shadow roots)
    fn shadow(&self, i: usize) -> bool {
        !self.piece && self.doc.nodes[i].tag == "template" && shadow_root(&self.doc.nodes, i)
    }
    fn make(&mut self, i: usize, parent: JSValue, place: usize, depth: usize, drawn: bool) -> JSValue {
        let doc = self.doc;
        let n = &doc.nodes[i];
        if n.tag.is_empty() || n.tag == "#comment" {
            return self.letters(Some(i), if n.tag.is_empty() { 3 } else { 8 }, &n.text, parent, place);
        }
        let template = n.tag == "template";
        let shadow = self.shadow(i);
        let drawn = drawn || n.tag == "svg";
        let e = if shadow {
            self.node(Some(i), 11, self.kit[3], parent, place)
        } else {
            let (like, tags) = if drawn { (9, 10) } else { (0, 4) };
            let a = atom(self.c, &n.tag);
            let p = V(self.c, unsafe { JS_GetProperty(self.c, self.kit[tags], a) });
            unsafe { JS_FreeAtom(self.c, a) };
            self.node(Some(i), 1, if p.some() { p.1 } else { self.kit[like] }, parent, place)
        };
        self.put(e, 2, self.name(&n.tag));
        let pairs: Vec<JSValue> = n.attrs.iter().map(|(k, v)| self.list(&[self.name(k), self.text(v)])).collect();
        self.put(e, 5, self.list(&pairs));
        let class = match n.attr("class") {
            None => JS_UNDEFINED,
            Some(v) => Self::int(match self.classes.get(v) {
                Some(k) => *k,
                None => {
                    let t = self.text(v);
                    let k = unsafe { JS_VALUE_GET_INT(self.call(6, &mut [t])) };
                    unsafe { JS_FreeValue(self.c, t) };
                    self.classes.insert(v, k);
                    k
                }
            }),
        };
        self.put(e, 3, class);
        let id = n.attr("id").map_or(JS_UNDEFINED, |v| self.text(v));
        self.put(e, 4, id);
        if let Some(v) = n.attr("id") {
            unsafe {
                let a = atom(self.c, v);
                JS_DefinePropertyValue(self.c, self.kit[11], a, JS_TRUE, JS_PROP_C_W_E as c_int);
                JS_FreeAtom(self.c, a);
            }
        }
        // these are reached by their names too, as in document.login.user
        if matches!(n.tag.as_str(), "input" | "select" | "textarea" | "button" | "fieldset" | "output" | "form" | "img" | "iframe" | "embed" | "object") {
            for (k, by) in [("id", JS_FALSE), ("name", JS_TRUE)] {
                if let Some(v) = n.attr(k) {
                    let v = self.text(v);
                    self.call(7, &mut [v, e, by]);
                    unsafe { JS_FreeValue(self.c, v) };
                }
            }
        }
        if n.tag == "script" {
            self.put(e, 11, JS_TRUE);
        }
        // what is in a template lives in .content, outside the page, as in a browser
        // (place -1 tells it from other fragments)
        let host = if template && !shadow { self.node(None, 11, self.kit[3], JS_NULL, usize::MAX) } else { e };
        let mut kids = Vec::new();
        if depth < 400 {
            // raw text elements keep their text as one child
            if matches!(n.tag.as_str(), "script" | "style" | "textarea" | "title") && !n.text.is_empty() && n.children.is_empty() {
                kids.push(self.letters(None, 3, &n.text, host, 0));
            }
            for &k in &n.children {
                let v = self.make(k, host, kids.len(), depth + 1, drawn && n.tag != "foreignobject");
                // (a shadow root is no child: its element got hold of it)
                if self.shadow(k) {
                    unsafe { JS_FreeValue(self.c, v) };
                } else {
                    kids.push(v);
                }
            }
        }
        self.put(host, 0, self.list(&kids));
        if template && !shadow {
            self.put(e, 0, self.list(&[]));
            self.put(e, 10, host);
        }
        if shadow {
            self.call(8, &mut [parent, e]);
        }
        e
    }
}

/// Makes the nodes of a parsed page or piece of markup and puts those at the top into `out`. ids: the last
/// number given to a node, before and after. A whole page drops the blank text around <html>; a piece of
/// markup keeps every space, which frameworks count on when they walk it. drawn: it goes into a drawing.
pub fn grow(ctx: &Ctx, doc: &Doc, piece: bool, drawn: bool, kit: &Array, ids: i32, out: &Array) -> i32 {
    let c = ctx.as_raw().as_ptr();
    let kit: [V; 12] = std::array::from_fn(|i| V(c, unsafe { JS_GetPropertyUint32(c, kit.as_raw(), i as u32) }));
    let names = NAMES.map(|n| atom(c, n));
    let mut m = Maker { c, names, kit: std::array::from_fn(|i| kit[i].1), id: ids + if piece { 0 } else { doc.nodes.len() as i32 }, base: ids, piece, doc, classes: HashMap::new() };
    let mut n = 0;
    for &i in doc.nodes.first().map_or(&[][..], |root| &root.children) {
        if piece || !doc.nodes[i].tag.is_empty() || !doc.nodes[i].text.trim().is_empty() {
            let v = m.make(i, JS_NULL, 0, 0, drawn);
            unsafe { JS_SetPropertyUint32(c, out.as_raw(), n, v) };
            n += 1;
        }
    }
    for a in names {
        unsafe { JS_FreeAtom(c, a) };
    }
    m.id
}

/// A value of the page, given back when dropped.
struct V(*mut JSContext, JSValue);

impl Drop for V {
    #[inline(always)]
    fn drop(&mut self) {
        unsafe { JS_FreeValue(self.0, self.1) }
    }
}

// None: the page threw an error on the way
impl V {
    #[inline(always)]
    fn of(c: *mut JSContext, v: JSValue) -> Option<V> {
        (!unsafe { JS_IsException(v) }).then_some(V(c, v))
    }
    #[inline(always)]
    fn get(&self, names: *mut JSValue, i: usize) -> Option<V> {
        V::of(self.0, unsafe { JS_GetProperty(self.0, self.1, JS_VALUE_GET_INT(*names.add(i)) as JSAtom) })
    }
    #[inline(always)]
    fn at(&self, i: u32) -> Option<V> {
        V::of(self.0, unsafe { JS_GetPropertyUint32(self.0, self.1, i) })
    }
    #[inline(always)]
    fn is(&self, o: &V) -> bool {
        unsafe { JS_IsStrictEqual(self.0, self.1, o.1) }
    }
    #[inline(always)]
    fn some(&self) -> bool {
        unsafe { JS_IsObject(self.1) }
    }
    #[inline(always)]
    fn text(&self) -> bool {
        unsafe { JS_IsString(self.1) }
    }
    #[inline(always)]
    fn copy(&self) -> JSValue {
        unsafe { JS_DupValue(self.0, self.1) }
    }
}

/// Does an element fit a rule: [tag or object of tags, table of the classes that fit, id, attribute, what else to ask]?
#[cfg_attr(fast, optimize(speed))]
fn fits(rule: &[V; 5], e: &V, names: *mut JSValue) -> Option<bool> {
    let [tag, class, id, attr, more] = rule;
    if tag.text() {
        if !e.get(names, 2)?.is(tag) {
            return Some(false);
        }
    } else if tag.some() {
        let name = e.get(names, 2)?;
        unsafe {
            let atom = JS_ValueToAtom(e.0, name.1);
            let known = V::of(e.0, JS_GetProperty(e.0, tag.1, atom));
            JS_FreeAtom(e.0, atom);
            if JS_IsUndefined(known?.1) {
                return Some(false);
            }
        }
    }
    if class.some() {
        let k = e.get(names, 3)?;
        if !unsafe { JS_IsInt(k.1) && JS_VALUE_GET_TAG(class.at(JS_VALUE_GET_INT(k.1) as u32)?.1) == JS_TAG_BOOL } {
            return Some(false);
        }
    }
    if id.text() && !e.get(names, 4)?.is(id) {
        return Some(false);
    }
    if attr.text() {
        let all = e.get(names, 5)?;
        let mut i = 0;
        loop {
            let pair = all.at(i)?;
            if !pair.some() {
                return Some(false);
            }
            if pair.at(0)?.is(attr) {
                break;
            }
            i += 1;
        }
    }
    if more.some() {
        let yes = V::of(e.0, unsafe { JS_Call(e.0, more.1, JS_UNDEFINED, 1, &e.1 as *const JSValue as *mut JSValue) })?;
        return Some(unsafe { JS_ToBool(e.0, yes.1) } > 0);
    }
    Some(true)
}

/// __find(root, rules, how, kind of list): the elements below root that fit one of the rules, in the
/// order of the page. how: 1 = only the first one, 2 = only root's own children.
unsafe extern "C" fn find(c: *mut JSContext, _: JSValue, argc: c_int, argv: *mut JSValue, _: c_int, names: *mut JSValue) -> JSValue {
    if argc < 4 {
        return JS_UNDEFINED;
    }
    let arg = |i| unsafe { V(c, JS_DupValue(c, *argv.add(i))) };
    search(arg(0), arg(1), unsafe { JS_VALUE_GET_INT(*argv.add(2)) }, arg(3), names).unwrap_or(JS_EXCEPTION)
}

#[cfg_attr(fast, optimize(speed))]
fn search(root: V, list: V, how: i32, kind: V, names: *mut JSValue) -> Option<JSValue> {
    let c = root.0;
    let mut rules = Vec::new();
    while let rule = list.at(rules.len() as u32)?
        && rule.some()
    {
        rules.push([rule.at(0)?, rule.at(1)?, rule.at(2)?, rule.at(3)?, rule.at(4)?]);
    }
    let mut found: Vec<V> = Vec::new();
    let mut above = Vec::new();
    let mut here = (root.get(names, 0)?, 0);
    // (a page can tie its nodes into a ring: this ends all the same)
    for _ in 0..10_000_000 {
        let e = here.0.at(here.1)?;
        here.1 += 1;
        if !e.some() {
            match above.pop() {
                Some(up) => here = up,
                None => break,
            }
            continue;
        }
        if unsafe { JS_VALUE_GET_INT(e.get(names, 1)?.1) } != 1 {
            continue;
        }
        let below = if how & 2 == 0 && above.len() < 10_000 { Some(e.get(names, 0)?) } else { None };
        let mut hit = false;
        for rule in &rules {
            hit = hit || fits(rule, &e, names)?;
        }
        if hit {
            if how & 1 == 1 {
                return Some(e.copy());
            }
            found.push(e);
        }
        if let Some(below) = below {
            above.push(std::mem::replace(&mut here, (below, 0)));
        }
    }
    if how & 1 == 1 {
        return Some(JS_NULL);
    }
    let all: Vec<JSValue> = found.into_iter().map(|e| std::mem::ManuallyDrop::new(e).1).collect();
    let all = V::of(c, unsafe { JS_NewArrayFrom(c, all.len() as c_int, all.as_ptr()) })?;
    unsafe { JS_SetPrototype(c, all.1, kind.1) };
    Some(all.copy())
}

/// __up(node, stop): `stop` if it is the node or above it, otherwise what is at the very top.
#[cfg_attr(fast, optimize(speed))]
unsafe extern "C" fn up(c: *mut JSContext, _: JSValue, argc: c_int, argv: *mut JSValue, _: c_int, names: *mut JSValue) -> JSValue {
    if argc < 2 {
        return JS_UNDEFINED;
    }
    let (mut n, stop) = unsafe { (V(c, JS_DupValue(c, *argv)), V(c, JS_DupValue(c, *argv.add(1)))) };
    for _ in 0..100_000 {
        if !n.some() || n.is(&stop) {
            break;
        }
        match n.get(names, 6) {
            None => return JS_EXCEPTION,
            Some(p) if p.some() => n = p,
            _ => break,
        }
    }
    n.copy()
}

/// __blank(prototype, kind, number, tag or text, children of a text): an empty element, a text or a
/// comment. (An assignment to a new field in a script first looks for a setter in all the prototypes.)
unsafe extern "C" fn blank(c: *mut JSContext, _: JSValue, argc: c_int, argv: *mut JSValue, _: c_int, names: *mut JSValue) -> JSValue {
    if argc < 4 {
        return JS_UNDEFINED;
    }
    unsafe {
        let arg = |i| *argv.add(i);
        let o = JS_NewObjectProto(c, arg(0));
        let put = |i, v| {
            JS_DefinePropertyValue(c, o, JS_VALUE_GET_INT(*names.add(i)) as JSAtom, v, (JS_PROP_CONFIGURABLE | JS_PROP_WRITABLE | JS_PROP_ENUMERABLE) as c_int);
        };
        let last = JS_DupValue(c, arg(3));
        put(1, arg(1));
        put(6, JS_NULL);
        put(7, arg(2));
        put(8, JS_MKVAL(JS_TAG_INT, 0));
        if argc > 4 {
            put(0, JS_DupValue(c, arg(4)));
            put(9, last);
        } else {
            put(2, last);
            put(5, JS_NewArray(c));
            put(3, JS_UNDEFINED);
            put(4, JS_UNDEFINED);
            put(0, JS_NewArray(c));
        }
        o
    }
}

/// What the window has by the name of an element. This stands behind everything else the window has; `o` was
/// made with the list of all names there ever were, and the list comes from the function that knows what
/// a name means now.
unsafe extern "C" fn named(c: *mut JSContext, d: *mut JSPropertyDescriptor, o: JSValue, a: JSAtom) -> c_int {
    unsafe {
        let ids = JS_MKPTR(JS_TAG_OBJECT, JS_GetAnyOpaque(o, &mut 0));
        if JS_GetOwnProperty(c, null_mut(), ids, a) <= 0 {
            return 0;
        }
        let (f, name) = (V(c, JS_GetPrototype(c, ids)), V(c, JS_AtomToString(c, a)));
        let v = JS_Call(c, f.1, JS_UNDEFINED, 1, [name.1].as_mut_ptr());
        if !JS_IsObject(v) {
            return if JS_IsException(v) { -1 } else { 0 };
        }
        match d.as_mut() {
            Some(d) => *d = JSPropertyDescriptor { flags: (JS_PROP_CONFIGURABLE | JS_PROP_WRITABLE) as c_int, value: v, getter: JS_UNDEFINED, setter: JS_UNDEFINED },
            None => JS_FreeValue(c, v),
        }
        1
    }
}

/// __named(list, prototype): an object that answers as above.
unsafe extern "C" fn by_name(c: *mut JSContext, _: JSValue, _: c_int, args: *mut JSValue, _: c_int, _: *mut JSValue) -> JSValue {
    static HOOKS: JSClassExoticMethods = JSClassExoticMethods { get_own_property: Some(named), get_own_property_names: None, delete_property: None, define_own_property: None, has_property: None, get_property: None, set_property: None };
    unsafe {
        let (rt, mut id) = (JS_GetRuntime(c), 0);
        JS_NewClassID(rt, &mut id);
        JS_NewClass(rt, id, &JSClassDef { class_name: c"Window".as_ptr(), finalizer: None, gc_mark: None, call: None, exotic: &raw const HOOKS as *mut _ });
        let o = JS_NewObjectProtoClass(c, *args.add(1), id);
        JS_SetOpaque(o, JS_VALUE_GET_PTR(*args));
        o
    }
}

/// Gives a page's engine __find, __up, __blank and __named.
pub fn install(ctx: &Ctx) {
    let c = ctx.as_raw().as_ptr();
    unsafe {
        let mut names = NAMES.map(|n| JS_MKVAL(JS_TAG_INT, atom(c, n) as i32));
        let g = V(c, JS_GetGlobalObject(c));
        for (name, f, args) in [(c"__find", Some(find as _), 4), (c"__up", Some(up as _), 2), (c"__blank", Some(blank as _), 5), (c"__named", Some(by_name as _), 2)] {
            let f: JSCFunctionData = f;
            JS_SetPropertyStr(c, g.1, name.as_ptr(), JS_NewCFunctionData(c, f, args, 0, names.len() as c_int, names.as_mut_ptr()));
        }
    }
}
