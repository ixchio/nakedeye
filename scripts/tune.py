#!/usr/bin/env python3
"""Tunes the script engine for the release build (called by build-small.sh).

Everything in nakedeye is compiled for size, but a few dozen small functions of QuickJS take 80% of
the time a page's scripts need. This copies the crate out of cargo's cache and marks just those to be
compiled for speed: pages run 12 to 30% faster for 12 KB. Nothing in the crate's logic is changed.

Usage: tune.py <rust-target> <folder for the copies>. Prints the cargo setting that uses the copies.
"""
import json, os, re, shutil, subprocess, sys

HOT = """
JS_CallInternal js_dup find_own_property JS_SetPropertyInternal2 JS_FreeValueRT js_free_value_rt
js_arena_malloc js_arena_free js_arena_usable_size js_malloc js_malloc_rt js_free_rt js_calloc_rt
js_realloc_rt mark_children prop_hash_end JS_GetPropertyInternal add_property add_shape_property
JS_FreeValue set_value JS_TryGetPropertyInt64 JS_GetOwnPropertyInternal2 JS_GetOwnPropertyInternal
__JS_FindAtom JS_SetPropertyValue __JS_AtomToValue JS_CreateProperty resize_properties
JS_NewObjectFromShape js_poll_interrupts js_call_c_function js_strict_eq2 js_strict_eq_slow
JS_DupAtom JS_HasProperty JS_SetPropertyInt64 JS_SetPropertyInternal js_get_fast_array_element
gc_decref_child gc_scan_incref_child free_gc_object __JS_FreeAtom JS_FreeAtom js_array_mark
free_property js_shape_hash_link js_shape_hash_unlink js_new_shape_nohash js_free_shape
js_free_shape0 js_get_length32 JS_ValueToAtom js_closure2 js_create_array
""".split()

# Each compiler's way to treat some functions of a file differently. (js_free_value_rt is kept out of
# its callers, so that the check in front of it is small enough to be put into them.)
HEAD = """
#if defined(__clang__)
#define HOT_ON _Pragma("clang attribute pop")
#define HOT_OFF _Pragma("clang attribute push(__attribute__((minsize)), apply_to = function)")
#define APART __attribute__((noinline))
HOT_OFF
#elif defined(__GNUC__)
#define HOT_ON _Pragma("GCC push_options") _Pragma("GCC optimize(\\"O2\\")")
#define HOT_OFF _Pragma("GCC pop_options")
#define APART __attribute__((noinline))
#else
#define HOT_ON __pragma(optimize("t", on))
#define HOT_OFF __pragma(optimize("", on))
#define APART __declspec(noinline)
#endif
"""
TAIL = "\n#if defined(__clang__)\n#pragma clang attribute pop\n#endif\n"


def definition(text, name):
    """Where the function `name` starts and ends: its first line has a { before any ;"""
    for m in re.finditer(r"^(?:[A-Za-z_][\w ]*[ \*]+)%s\(" % name, text, re.M):
        brace, semi = text.find("{", m.end()), text.find(";", m.end())
        if brace >= 0 and (semi < 0 or brace < semi):
            return m.start(), text.index("\n}\n", m.start()) + 3
    sys.exit(f"tune.py: {name} is not in this version of QuickJS")


def engine(folder):
    for name in ["quickjs.c", "libregexp.c", "libunicode.c", "dtoa.c"]:
        path = os.path.join(folder, "quickjs", name)
        text = open(path, encoding="utf-8").read()
        for f in HOT if name == "quickjs.c" else []:
            a, b = definition(text, f)
            text = text[:a] + "HOT_ON\n" + ("APART " if f == "js_free_value_rt" else "") + text[a:b] + "HOT_OFF\n" + text[b:]
        open(path, "w", encoding="utf-8", newline="\n").write(HEAD + text + TAIL)
    # clang can only be told to save space on top of a fast build, not the other way round
    path = os.path.join(folder, "build.rs")
    text = open(path, encoding="utf-8").read()
    start = "let mut builder = cc::Build::new();"
    assert text.count(start) == 1
    if "apple" in target:
        text = text.replace(start, start + "\n    builder.opt_level(2);")
    open(path, "w", encoding="utf-8", newline="\n").write(text)


target, out = sys.argv[1], os.path.abspath(sys.argv[2])
meta = json.loads(subprocess.run(["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", target], check=True, stdout=subprocess.PIPE).stdout)
copies = []
for package in meta["packages"]:
    change = {"rquickjs-sys": engine}.get(package["name"])
    if change:
        folder = os.path.join(out, package["name"])
        shutil.rmtree(folder, ignore_errors=True)
        shutil.copytree(os.path.dirname(package["manifest_path"]), folder)
        change(folder)
        copies.append(folder.replace("\\", "/"))
print("paths=" + json.dumps(copies))
