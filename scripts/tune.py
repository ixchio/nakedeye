#!/usr/bin/env python3
"""Tunes two libraries for the release build (called by build-small.sh), in copies of their own.

QuickJS, the script engine: everything in nakedeye is compiled for size, but a few dozen small
functions of the engine take 80% of the time a page's scripts need. Just those are marked to be
compiled for speed: pages run 12 to 30% faster for 12 KB. Nothing in its logic is changed.

ring, the cryptography: it holds 176 KB of multiples of two fixed points, ready to add up, so that a
server can make thousands of keys a second. nakedeye makes one or two for each connection. They are
computed with ring's own general multiplication instead, which ring uses in the same handshake for
the other side's key: about 0.1 ms more per connection. scripts/tune_test.py compares the results.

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
    sys.exit(f"tune.py: {name} is not in this version of the library")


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


def replace_body(text, name, body):
    a, b = definition(text, name)
    return text[:a] + text[a:text.index("{", a)] + "{\n" + body + "}\n" + text[b:]


def crypto(folder):
    path = os.path.join(folder, "crypto", "fipsmodule", "ec", "p256-nistz.c")
    text = open(path, encoding="utf-8").read()
    table = '#include "p256-nistz-table.h"'
    assert text.count(table) == 1
    # the first entry of the table: the generator itself, in the form the multiplication takes
    text = text.replace(table, """static const BN_ULONG ONE_G[2][P256_LIMBS] = {
    {TOBN(0x79e730d4, 0x18a9143c), TOBN(0x75ba95fc, 0x5fedb601),
     TOBN(0x79fb732b, 0x77622510), TOBN(0x18905f76, 0xa53755c6)},
    {TOBN(0xddf25357, 0xce95560a), TOBN(0x8b4ab8e4, 0xba19e45c),
     TOBN(0xd2e88688, 0xdd21f325), TOBN(0x8571ff18, 0x25885d85)},
};""")
    text = replace_body(text, "p256_point_mul_base", "  p256_point_mul(r, scalar, ONE_G[0], ONE_G[1]);\n")
    text = replace_body(text, "p256_point_mul_base_vartime", "  p256_point_mul(r, g_scalar, ONE_G[0], ONE_G[1]);\n")
    # what only the table needed
    for name in ["booth_recode_w7", "calc_first_wvalue", "calc_wvalue"]:
        a, b = definition(text, name)
        text = text[:a] + text[b:]
    open(path, "w", encoding="utf-8", newline="\n").write(text)

    path = os.path.join(folder, "crypto", "curve25519", "curve25519.c")
    text = open(path, encoding="utf-8").read()
    text = replace_body(text, "x25519_public_from_private_generic_masked", """  static const uint8_t base[32] = {9};
  (void)use_adx;
  x25519_scalar_mult_generic_masked(out_public_value, private_key_masked, base);
""")
    open(path, "w", encoding="utf-8", newline="\n").write(text)


target, out = sys.argv[1], os.path.abspath(sys.argv[2])
meta = json.loads(subprocess.run(["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", target], check=True, stdout=subprocess.PIPE).stdout)
copies = []
for package in meta["packages"]:
    change = {"rquickjs-sys": engine, "ring": crypto}.get(package["name"])
    if change:
        folder = os.path.join(out, package["name"])
        shutil.rmtree(folder, ignore_errors=True)
        shutil.copytree(os.path.dirname(package["manifest_path"]), folder)
        change(folder)
        copies.append(folder.replace("\\", "/"))
print("paths=" + json.dumps(copies))
