#!/usr/bin/env python3
"""Prepares four libraries for the release build (called by build-small.sh), in copies of their own.

QuickJS, the script engine: everything in nakedeye is compiled for size, but a few dozen small
functions of the engine take 80% of the time a page's scripts need. Just those are marked to be
compiled for speed: pages run 12 to 30% faster for 12 KB. Functions in long scripts are read when
something calls them (lazy.c, next to this file): most never are, so that scripts load three times
faster. Besides, three functions that pages don't rely on yet are left out with the bytecode reader
that only they need, and its messages are put together by 60 lines here instead of the C library's
printf.

ring, the cryptography: it holds 176 KB of multiples of two fixed points, ready to add up, so that a
server can make thousands of keys a second. nakedeye makes one or two for each connection. They are
computed with ring's own general multiplication instead, which ring uses in the same handshake for
the other side's key: about 0.1 ms more per connection. And where ring has the same routine for
several kinds of processors, two are kept: the plain one, and that for processors with AES and SHA
instructions. scripts/tune_test.py compares the results.

rustls and rustls-webpki, encrypted connections: what only a server, QUIC, encrypted hellos, packed
certificates and lists of revoked ones need is left out. All checks of a connection stay as they are.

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


# Printing for the engine's messages and dates, which only know %s, %c, %d, %u and %x: the C library's
# own brings along floating point and wide characters (10 KB with a static musl).
PRINT = r"""
#include <math.h>
#include <pthread.h>
#include <stdarg.h>
#include <stdint.h>
#include <stdio.h>
int ne_vsnprintf(char *to, size_t size, const char *f, va_list ap);
int ne_snprintf(char *to, size_t size, const char *f, ...);
#undef printf
#undef snprintf
#undef vsnprintf
#define printf(...) ((void)0)
#define snprintf ne_snprintf
#define vsnprintf ne_vsnprintf
"""
PRINT_BODY = r"""
int ne_vsnprintf(char *to, size_t size, const char *f, va_list ap)
{
    size_t n = 0;
#define PUT(c) do { if (n + 1 < size) to[n] = (c); n++; } while (0)
    for (; *f; f++) {
        char num[24], sign = 0;
        const char *s = num + sizeof(num);
        int zero = 0, left = 0, plus = 0, wide = 0, most = -1, big = 0, len = 0;
        if (*f != '%') {
            PUT(*f);
            continue;
        }
        for (f++; *f == '0' || *f == '-' || *f == '+'; f++) {
            zero |= *f == '0';
            left |= *f == '-';
            plus |= *f == '+';
        }
        if (*f == '*')
            wide = va_arg(ap, int), f++;
        for (; *f >= '0' && *f <= '9'; f++)
            wide = wide * 10 + *f - '0';
        if (*f == '.') {
            most = 0;
            if (*++f == '*')
                most = va_arg(ap, int), f++;
            for (; *f >= '0' && *f <= '9'; f++)
                most = most * 10 + *f - '0';
        }
        for (; *f == 'l' || *f == 'z'; f++)
            big = 1;
        if (*f == 's') {
            s = va_arg(ap, const char *);
            if (!s)
                s = "(null)";
            while (most != len && s[len])
                len++;
        } else if (*f == 'd' || *f == 'u' || *f == 'x') {
            uint64_t v;
            unsigned base = *f == 'x' ? 16 : 10;
            if (*f == 'd') {
                int64_t i = big ? va_arg(ap, int64_t) : va_arg(ap, int);
                sign = i < 0 ? '-' : plus ? '+' : 0;
                v = i < 0 ? -(uint64_t)i : (uint64_t)i;
            } else {
                v = big ? va_arg(ap, uint64_t) : va_arg(ap, unsigned);
            }
            do {
                *(char *)--s = "0123456789abcdef"[v % base];
                len++;
            } while (v /= base);
        } else {
            *(char *)--s = *f == 'c' ? va_arg(ap, int) : *f;
            len = 1;
        }
        wide -= len + !!sign;
        if (!left && !zero)
            for (; wide > 0; wide--)
                PUT(' ');
        if (sign)
            PUT(sign);
        if (!left)
            for (; wide > 0; wide--)
                PUT('0');
        for (; len > 0; len--)
            PUT(*s++);
        for (; wide > 0; wide--)
            PUT(' ');
    }
#undef PUT
    if (size)
        to[n < size ? n : size - 1] = 0;
    return n;
}

int ne_snprintf(char *to, size_t size, const char *f, ...)
{
    va_list ap;
    int n;
    va_start(ap, f);
    n = ne_vsnprintf(to, size, f, ap);
    va_end(ap);
    return n;
}

/* (this one of the C library's prints, too, and the names of threads are only for looking at) */
int pthread_setname_np(pthread_t thread, const char *name)
{
    return 0;
}

/* The engine needs these for doubles, so nothing else is needed for floats. */
#define ONE(name) float name##f(float x) { return (float)name(x); }
#define TWO(name) float name##f(float x, float y) { return (float)name(x, y); }
ONE(sin) ONE(cos) ONE(tan) ONE(atan) ONE(cbrt) TWO(atan2) TWO(pow) TWO(fmod) TWO(hypot)
"""


def engine(folder):
    # Three functions of the newest JavaScript come as 6 KB of ready-made bytecode, and are all that
    # needs the reader for it. Array.fromAsync is in src/dom.js instead; the other two have yet to
    # reach most browsers, so that pages look before they use them.
    path = os.path.join(folder, "quickjs", "quickjs.c")
    text = open(path, encoding="utf-8").read()
    text, n = re.subn(r'#include "builtin-[a-z-]+\.h"\n', "", text)
    text, m = re.subn(r"    JS_DefineAutoInitProperty\(ctx, obj\d, \w+,\s+JS_AUTOINIT_ID_BYTECODE,[^;]*;\n", "", text)
    assert (n, m) == (3, 3)
    text = replace_body(text, "js_bytecode_autoinit", "    return JS_UNDEFINED;\n")
    for name in ["js_call_function", "js_getOwnPropertyKeys", "js_hasOwnEnumProperty", "js_bytecode_eval"]:
        a, b = definition(text, name)
        text = text[:a] + text[b:]
    text = lazy(text)
    # numbers in JSON are read the way those in scripts are
    old = "s->token.u.num.val = js_float64(strtod((const char *)p_start, NULL));"
    assert text.count(old) == 1
    text = text.replace(old, "JSATODTempMem mem;\n    s->token.u.num.val = js_float64(js_atod((const char *)p_start, NULL, 10, 0, &mem));")
    open(path, "w", encoding="utf-8", newline="\n").write(text)
    for name in ["quickjs.c", "libregexp.c", "libunicode.c", "dtoa.c"]:
        path = os.path.join(folder, "quickjs", name)
        text = open(path, encoding="utf-8").read()
        for f in HOT if name == "quickjs.c" else []:
            a, b = definition(text, f)
            text = text[:a] + "HOT_ON\n" + ("APART " if f == "js_free_value_rt" else "") + text[a:b] + "HOT_OFF\n" + text[b:]
        if "linux" in target:
            text = PRINT + text + (PRINT_BODY if name == "quickjs.c" else "")
        open(path, "w", encoding="utf-8", newline="\n").write(HEAD + text + TAIL)
    # clang can only be told to save space on top of a fast build, not the other way round
    path = os.path.join(folder, "build.rs")
    text = open(path, encoding="utf-8").read()
    start = "let mut builder = cc::Build::new();"
    assert text.count(start) == 1
    if "apple" in target:
        text = text.replace(start, start + "\n    builder.opt_level(2);")
    open(path, "w", encoding="utf-8", newline="\n").write(text)


def lazy(text):
    """Puts the parts of lazy.c where they belong, and has the rest of the engine use them."""
    with open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "lazy.c"), encoding="utf-8") as f:
        parts = dict(part.split("\n", 1) for part in re.split("^//@ ", f.read(), flags=re.M)[1:])

    def before(text, name, part):
        a, _ = definition(text, name)
        return text[:a] + parts[part].rstrip("\n") + "\n\n" + text[a:]

    text = swap(text, "quickjs.c", (
        "typedef struct JSFunctionBytecode {",
        parts["types"] + "typedef struct JSFunctionBytecode {"
    ), (
        "    /* XXX: 5 bits available */\n    uint8_t *byte_code_buf;",
        "    uint8_t in_module : 1;\n    uint8_t func_type : 4;\n"
        "    uint32_t asleep; /* not read yet: where its parameters begin in its source, plus one */\n"
        "    JSScript *script;\n    uint8_t *byte_code_buf;"
    ), (
        "static void free_function_bytecode(JSRuntime *rt, JSFunctionBytecode *b);",
        "static void free_function_bytecode(JSRuntime *rt, JSFunctionBytecode *b);\n"
        "static JSFunctionBytecode *js_wake(JSObject *p);\n"
        "static void js_free_script(JSRuntime *rt, JSScript *script);"
    ), (
        "    char *source;  /* raw source, utf-8 encoded */",
        "    uint32_t asleep;\n    bool in_module;\n    JSScript *script;\n    char *source;  /* in the script */"
    ), (
        "    bool is_module; /* parsing a module */\n",
        "    bool is_module; /* parsing a module */\n    bool lazy; /* functions may be put off */\n"
        "    bool waking; /* the next one was */\n    JSScript *script;\n"
    ), (    # a script's text is kept once, not again for each function in it
        "    js_free_rt(rt, b->source);\n", "    js_free_script(rt, b->script);\n"
    ), (
        "    js_free(ctx, fd->source);\n", "    js_free_script(ctx->rt, fd->script);\n"
    ), (
        "    js_free(ctx, ctor_fd->source);\n", ""
    ), (
        "    ctor_fd->source = js_strndup(ctx, (const char *)class_start_ptr, ctor_fd->source_len);\n"
        "    if (!ctor_fd->source)\n        goto fail;\n",
        "    ctor_fd->source = js_hold(s, class_start_ptr, ctor_fd);\n"
    ), (
        "            fd->source = js_strndup(ctx, (const char *)ptr, fd->source_len);\n"
        "            if (!fd->source)\n                goto fail;\n",
        "            fd->source = js_hold(s, ptr, fd);\n"
    ), (
        "        fd->source = js_strndup(ctx, (const char *)ptr, fd->source_len);\n"
        "        if (!fd->source)\n            goto fail;\n",
        "        fd->source = js_hold(s, ptr, fd);\n"
    ), (
        "    b->source = fd->source;\n",
        "    b->source = fd->source;\n    b->script = fd->script;\n    b->asleep = fd->asleep;\n"
        "    b->in_module = fd->in_module;\n    b->func_type = fd->func_type;\n"
        "    b->defined_arg_count = fd->defined_arg_count;\n"
    ), (
        "    free_bytecode_atoms(ctx->rt, fd->byte_code.buf, fd->byte_code.size,\n",
        "    free_bytecode_atoms(ctx->rt, fd->byte_code.buf, fd->asleep ? 0 : fd->byte_code.size,\n"
    ), (
        "    fd->filename = JS_NewAtom(ctx, filename);\n    fd->line_num = line_num;",
        "    fd->filename = parent ? JS_DupAtom(ctx, parent->filename) : JS_NewAtom(ctx, filename);\n"
        "    fd->line_num = line_num;"
    ), (    # looking ahead tells = from ==
        "            if (*p == '>')\n                return TOK_ARROW;\n            break;\n"
        "        default:\n            if (lre_js_is_ident_first(c)) {",
        "            if (*p == '>')\n                return TOK_ARROW;\n"
        "            if (*p == '=')\n                return TOK_EQ;\n            break;\n"
        "        default:\n            if (lre_js_is_ident_first(c)) {"
    ), (    # a function is put off, or read because its time has come
        "    bool create_func_var = false;\n\n"
        "    is_expr = (func_type != JS_PARSE_FUNC_STATEMENT &&\n               func_type != JS_PARSE_FUNC_VAR);\n",
        "    bool create_func_var = false;\n    bool waking = s->waking;\n\n"
        "    is_expr = (func_type != JS_PARSE_FUNC_STATEMENT &&\n               func_type != JS_PARSE_FUNC_VAR);\n"
        "    s->waking = false;\n    if (waking) {\n        func_name = JS_DupAtom(ctx, func_name);\n"
        "        goto waking;\n    }\n"
    ), (
        "    fd = js_new_function_def(ctx, fd, false, is_expr, s->filename,\n"
        "                             function_line_num, function_col_num);\n",
        "waking:\n    fd = js_new_function_def(ctx, fd, false, is_expr, s->filename,\n"
        "                             function_line_num, function_col_num);\n"
    ), (
        "    /* parse arguments */\n    fd->has_simple_parameter_list = true;\n",
        "    if (!waking && js_put_off(s, fd, ptr)) {\n        if (next_token(s))\n            goto fail;\n"
        "        goto done;\n    }\n\n"
        "    /* parse arguments */\n    fd->has_simple_parameter_list = true;\n"
    ), (
        "done:\n    s->cur_func = fd->parent;\n",
        "done:\n    s->cur_func = fd->parent;\n    if (waking)\n        return 0;\n"
    ), (
        "    /* recompute scope linkage */\n",
        "    if (fd->asleep) {\n        js_look_up_names(ctx, fd);\n        if (fd->has_compile_error)\n"
        "            goto fail;\n        stack_size = 0;\n        goto asleep;\n    }\n\n"
        "    /* recompute scope linkage */\n"
    ), (
        "    if (compute_stack_size(ctx, fd, &stack_size) < 0)\n        goto fail;\n",
        "    if (compute_stack_size(ctx, fd, &stack_size) < 0)\n        goto fail;\nasleep:\n"
    ), (    # what is inside a 'with' is found by name only while it runs, as is what an eval defines
        "    case TOK_WITH:\n        if (s->cur_func->is_strict_mode) {",
        "    case TOK_WITH:\n        s->lazy = false;\n        if (s->cur_func->is_strict_mode) {"
    ), (    # before its first call
        "    b = p->u.func.function_bytecode;\n\n    if (unlikely(argc < b->arg_count",
        "    b = p->u.func.function_bytecode;\n    if (unlikely(b->asleep) && !(b = js_wake(p)))\n"
        "        return JS_EXCEPTION;\n\n    if (unlikely(argc < b->arg_count"
    ), (
        "    b = p->u.func.function_bytecode;\n    sf->is_strict_mode = b->is_strict_mode;\n    sf->is_constructor = false;",
        "    b = p->u.func.function_bytecode;\n    if (b->asleep && !(b = js_wake(p)))\n        return -1;\n"
        "    sf->is_strict_mode = b->is_strict_mode;\n    sf->is_constructor = false;"
    ), (    # the text is the script's own from the start
        "    bool is_strict_mode;\n\n    js_parse_init(ctx, s, input, input_len, filename, line);\n",
        "    JSScript *script;\n    bool is_strict_mode;\n\n"
        "    script = js_malloc(ctx, sizeof(*script) + input_len + 1);\n    if (!script)\n        return JS_EXCEPTION;\n"
        "    script->ref_count = 1;\n    script->len = input_len;\n    memcpy(script->text, input, input_len);\n"
        "    script->text[input_len] = '\\0';\n"
        "    js_parse_init(ctx, s, (const char *)script->text, input_len, filename, line);\n"
        "    s->script = script;\n    s->lazy = input_len > LAZY_SCRIPT;\n"
    ), (
        "            if (module_name == JS_ATOM_NULL)\n                return JS_EXCEPTION;\n            m = js_new_module_def(ctx, module_name);\n"
        "            if (!m)\n                return JS_EXCEPTION;\n            is_strict_mode = true;",
        "            if (module_name == JS_ATOM_NULL)\n                goto fail1;\n            m = js_new_module_def(ctx, module_name);\n"
        "            if (!m)\n                goto fail1;\n            is_strict_mode = true;"
    ), (
        "    if (flags & JS_EVAL_FLAG_COMPILE_ONLY) {\n        ret_val = fun_obj;",
        "    js_free_script(ctx->rt, script);\n    if (flags & JS_EVAL_FLAG_COMPILE_ONLY) {\n        ret_val = fun_obj;"
    ), (
        "    return ret_val;\n fail1:\n    if (m) {",
        "    return ret_val;\n fail1:\n    js_free_script(ctx->rt, script);\n    if (m) {"
    ))
    call = "                    fd->has_eval_call = true;\n"
    assert text.count(call) == 2
    text = text.replace(call, call + "                    s->lazy = false;\n")
    # the parser's own way to look ahead, which made every name on the way an atom, goes
    a, _ = definition(text, "is_regexp_allowed")
    _, b = definition(text, "js_parse_skip_parens_token")
    text = text[:a] + parts["skip"] + text[b:]
    for name, part in [("js_create_function", "names"), ("js_parse_function_decl2", "put off"), ("JS_EvalFunctionInternal", "wake")]:
        text = before(text, name, part)
    return text


def replace_body(text, name, body):
    a, b = definition(text, name)
    return text[:a] + text[a:text.index("{", a)] + "{\n" + body + "}\n" + text[b:]


def sections(folder):
    """Puts each function of the assembly files for Linux in a section of its own, as compilers do,
    so that the linker can leave out those that nothing calls. On a Mac it takes one line, after
    which every name begins a piece that may be moved or dropped."""
    for name in os.listdir(folder):
        if name.endswith(("-macosx.S", "-ios64.S")):
            path = os.path.join(folder, name)
            text, last = open(path, encoding="utf-8").read(), "ret"
            for line in text.split("\n"):
                start = re.match(r"(_\w+):", line)
                if start and not re.match(r"\s*(ret|jmp|b|br|\.byte\s+0xf3,0xc3)\b", last):
                    # a name within a function: the compiler keeps those with an L to itself
                    inner = start.group(1)
                    if re.search(rf"\.globl\s+{inner}\b", text):
                        sys.exit(f"tune.py: {name}: {inner} is in the middle of a function")
                    text = re.sub(rf"(?<![\w$]){inner}\b", "L" + inner, text)
                if re.match(r"\s+[a-z]|\.byte\s+0xf3,0xc3|\.long|\.inst", line):
                    last = line
                elif re.match(r"\.(?:text|section)", line):
                    last = "ret"
            with open(path, "w", encoding="utf-8", newline="\n") as f:
                f.write(text + "\n#if defined(__APPLE__)\n.subsections_via_symbols\n#endif\n")
        if not name.endswith(("-elf.S", "-linux64.S")):
            continue
        path = os.path.join(folder, name)
        out, last, code = [], "", True
        for line in open(path, encoding="utf-8").read().split("\n"):
            start = re.match(r"\.(?:globl|type)\s+(\w+)(?:\s*$|,\s*[@%]function)", line)
            if re.match(r"\.text|\.section", line):
                code = line.startswith(".text")
            elif start and start.group(1) != last:
                # no function may run on into the next one
                end = next((l for l in reversed(out) if re.match(r"\s+[a-z]|\.byte\s+0xf3,0xc3|\.inst", l)), "ret")
                if last and code and not re.match(r"\s*(ret|rep|jmp|b|br|\.byte\s+0xf3,0xc3)\b", end):
                    sys.exit(f"tune.py: {name}: {last} runs on into {start.group(1)}: {end!r}")
                last = start.group(1)
                out.append(f'.section .text.{last},"ax",%progbits')
            out.append(line)
        open(path, "w", encoding="utf-8", newline="\n").write("\n".join(out))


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

    # One version of each routine is enough besides the plain one: that for processors with AES, SHA
    # and carry-less multiplication, without the faster ones for AVX, AVX2 and ADX.
    edit(folder, "src/cpu.rs", ("""                    const STATICALLY_DETECTED: bool""", """                    if matches!(stringify!($Name).as_bytes(), b"Avx" | b"Avx2" | b"VAesClmul" | b"Movbe" | b"Adx" | b"Bmi1" | b"Bmi2") {
                        return None;
                    }
                    const STATICALLY_DETECTED: bool"""))
    path = os.path.join(folder, "src", "aead", "aes_gcm.rs")
    text = open(path, encoding="utf-8").read()
    both = '#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]\n    '
    for what in ["Simd(Combo<aes::vp::Key, gcm::fallback::Key>)", "    if let Some(cpu) = cpu.get_feature() {\n            return Self::new_ssse3", "#[inline(never)]\n    fn new_ssse3("]:
        assert text.count(both + what) == 1, what
        text = text.replace(both + what, '#[cfg(target_arch = "x86")]\n    ' + what)
    text, n = re.subn(r'target_arch = "x86_64",\s+(target_arch = "x86"\s+\)\)\]\s+DynKey::Simd\(c\))', r"\1", text)
    assert n == 2
    open(path, "w", encoding="utf-8", newline="\n").write(text)
    # (with a field that has no value, the keys of those two can't be made, and what would use them goes)
    for name in ["clmulavxmovbe", "vclmulavx2"]:
        name = f"src/aead/gcm/{name}.rs"
        edit(folder, name, ("pub struct Key {\n", "pub struct Key {\n    never: core::convert::Infallible,\n"))
        path = os.path.join(folder, *name.split("/"))
        text = open(path, encoding="utf-8").read()
        open(path, "w", encoding="utf-8", newline="\n").write(rust_body(text, "pub(in super::super) fn new(", "unreachable!()"))
    edit(folder, "src/digest/sha2/sha2_32.rs", ("""            } else if let Some(cpu) = cpu.get_feature() {
                sha2_32_ffi!(unsafe { Ssse3 => sha256_block_data_order_ssse3 }, state, data, cpu)
""", ""))
    edit(folder, "crypto/fipsmodule/ec/p256-nistz.c", ('#include "p256-nistz.h"\n', '#include "p256-nistz.h"\n#define avx2_available 0\n#define adx_bmi2_available 0\n'))
    sections(os.path.join(folder, "pregenerated"))
    for name in ["x86_64-mont-elf.S", "x86_64-mont-macosx.S"]:
        # (this choice is made in the assembly itself, by a flag that is now always 0)
        path = os.path.join(folder, "pregenerated", name)
        text = open(path, encoding="utf-8").read()
        text = re.sub(r"\.(extern|hidden|private_extern)\s+_?bn_sqrx8x_internal\n", "", text)
        text, n = re.subn(r"call\s+_?bn_sqrx8x_internal\n", "ud2\n", text)
        assert n == 1
        open(path, "w", encoding="utf-8", newline="\n").write(text)

    path = os.path.join(folder, "crypto", "curve25519", "curve25519.c")
    text = open(path, encoding="utf-8").read()
    text = replace_body(text, "x25519_public_from_private_generic_masked", """  static const uint8_t base[32] = {9};
  (void)use_adx;
  x25519_scalar_mult_generic_masked(out_public_value, private_key_masked, base);
""")
    open(path, "w", encoding="utf-8", newline="\n").write(text)


def swap(text, name, *changes):
    """Puts new text in place of old, and stops if the library isn't the one this was written for."""
    for old, new in changes:
        if text.count(old) != 1:
            sys.exit(f"tune.py: {name} is not as it was: {text.count(old)} times {old[:70]!r}")
        text = text.replace(old, new)
    return text


def edit(folder, name, *changes):
    path = os.path.join(folder, *name.split("/"))
    text = swap(open(path, encoding="utf-8").read(), name, *changes)
    open(path, "w", encoding="utf-8", newline="\n").write(text)


def rust_body(text, start, body):
    """The same text with another body for the function that begins with `start`."""
    a = text.index(start)
    b = text.index("{\n", a) + 1
    indent = re.search(r"( *)$", text[:a]).group(1)
    return text[:b] + "\n" + indent + "    " + body + text[text.index("\n" + indent + "}\n", b):]


def handshake(folder):
    # A client is never greeted by another client.
    edit(folder, "src/msgs/handshake.rs", (
        "HandshakePayload::ClientHello(ClientHelloPayload::read(&mut sub)?)",
        'return Err(InvalidMessage::UnexpectedMessage("ClientHello"));'))
    # No encrypted hello is ever set up here: with a field that has no value, its types have none
    # either, and the compiler leaves out all that handles them.
    never = "never: core::convert::Infallible,\n"
    edit(folder, "src/client/ech.rs",
         ("pub struct EchConfig {\n", "pub struct EchConfig {\n    " + never),
         ("pub struct EchGreaseConfig {\n", "pub struct EchGreaseConfig {\n    " + never),
         ("pub(crate) struct EchState {\n", "pub(crate) struct EchState {\n    " + never))
    path = os.path.join(folder, "src", "client", "ech.rs")
    text = open(path, encoding="utf-8").read()
    for start in ["    pub fn new(\n        ech_config_list", "    pub fn new(suite: &'static dyn Hpke", "    pub(crate) fn grease_ext(", "    pub(crate) fn new(\n        config: &EchConfig"]:
        text = rust_body(text, start.lstrip(" "), "unreachable!()")
    open(path, "w", encoding="utf-8", newline="\n").write(text)
    # Names of 353 old cipher suites that nothing in the library mentions.
    path = os.path.join(folder, "src", "enums.rs")
    text = open(path, encoding="utf-8").read()
    a = text.index("    !Debug:\n")
    text = text[:a] + text[text.index("    }\n}\n", a):]
    open(path, "w", encoding="utf-8", newline="\n").write(text)
    # Certificates are never asked for in packed form.
    edit(folder, "src/client/tls13.rs", ("Ok(if self.hello.offered_cert_compression {", "Ok(if false {"))
    edit(folder, "src/common_state.rs", ("        self.protocol == Protocol::Quic\n", "        false\n"))


def certificates(folder):
    # No lists of revoked certificates are ever given to it. (The same trick.)
    edit(folder, "src/crl/mod.rs", ("pub struct RevocationOptions<'a> {\n", "pub struct RevocationOptions<'a> {\n    never: core::convert::Infallible,\n"))
    path = os.path.join(folder, "src", "crl", "mod.rs")
    text = open(path, encoding="utf-8").read()
    open(path, "w", encoding="utf-8", newline="\n").write(rust_body(text, "pub fn build(self)", "unreachable!()"))


target, out = sys.argv[1], os.path.abspath(sys.argv[2])
meta = json.loads(subprocess.run(["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", target], check=True, stdout=subprocess.PIPE).stdout)
copies = []
for package in meta["packages"]:
    change = {"rquickjs-sys": engine, "ring": crypto, "rustls": handshake, "rustls-webpki": certificates}.get(package["name"])
    if change:
        folder = os.path.join(out, package["name"])
        shutil.rmtree(folder, ignore_errors=True)
        shutil.copytree(os.path.dirname(package["manifest_path"]), folder)
        change(folder)
        copies.append(folder.replace("\\", "/"))
print("paths=" + json.dumps(copies))
