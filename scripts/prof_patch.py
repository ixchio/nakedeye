#!/usr/bin/env python3
"""Temporary: a sampling profiler for the scripts of a page, in the copy of the engine. prof_patch.py FOLDER"""
import re, sys
p = sys.argv[1] + "/rquickjs-sys/quickjs/quickjs.c"
s = open(p).read()
code = r'''
/* ---- profiler ---- */
#include <signal.h>
#include <sys/time.h>
#include <stdlib.h>
static JSRuntime *volatile prof_rt;
static pthread_t prof_thread;
typedef struct { const void *key; int n, line; char name[64], file[100]; } ProfRow;
static ProfRow prof_t[3][8192];
static int prof_all, prof_other, prof_none, prof_dom;
static void prof_atom(char *to, int size, JSAtom a) {
    int i, n;
    JSAtomStruct *p;
    if (__JS_AtomIsTaggedInt(a) || a >= prof_rt->atom_size) { to[0] = '#'; to[1] = 0; return; }
    p = prof_rt->atom_array[a];
    if (!p || atom_is_free(p)) { to[0] = '!'; to[1] = 0; return; }
    n = p->len < size - 1 ? p->len : size - 1;
    for (i = 0; i < n; i++) { int c = p->is_wide_char ? str16(p)[i] : str8(p)[i]; to[i] = c < 32 || c > 126 ? '.' : c; }
    to[n] = 0;
}
static JSFunctionBytecode *prof_code(JSValue f) {
    JSObject *p;
    if (JS_VALUE_GET_TAG(f) != JS_TAG_OBJECT) return NULL;
    p = JS_VALUE_GET_OBJ(f);
    return js_class_has_bytecode(p->class_id) ? p->u.func.function_bytecode : NULL;
}
static int prof_ours(JSFunctionBytecode *b) {
    char f[32];
    prof_atom(f, sizeof f, b->filename);
    return !strncmp(f, "eval_script", 11);
}
static void prof_add(int t, const void *key, JSFunctionBytecode *b) {
    unsigned h = ((unsigned)((uintptr_t)key >> 4) * 2654435761u) >> 19, i;
    for (i = 0; i < 8192; i++, h = (h + 1) & 8191) {
        ProfRow *r = &prof_t[t][h];
        if (!r->key) {
            r->key = key;
            if (b) { prof_atom(r->name, sizeof r->name, b->func_name); prof_atom(r->file, sizeof r->file, b->filename); r->line = b->line_num; }
        }
        if (r->key == key) { r->n++; return; }
    }
}
static void prof_tick(int sig) {
    JSStackFrame *sf;
    JSFunctionBytecode *b, *last = NULL;
    (void)sig;
    if (!prof_rt) { prof_none++; return; }
    if (!pthread_equal(pthread_self(), prof_thread)) { prof_other++; return; }
    prof_all++;
    sf = prof_rt->current_stack_frame;
    if (!sf) { prof_none++; return; }
    b = prof_code(sf->cur_func);
    if (b) prof_add(0, b, b);
    else if (JS_VALUE_GET_TAG(sf->cur_func) == JS_TAG_OBJECT && JS_VALUE_GET_OBJ(sf->cur_func)->class_id == JS_CLASS_C_FUNCTION)
        prof_add(0, *(void **)&JS_VALUE_GET_OBJ(sf->cur_func)->u.cfunc.c_function, NULL);
    for (; sf; sf = sf->prev_frame) {
        b = prof_code(sf->cur_func);
        if (!b) continue;
        if (prof_ours(b)) { last = b; continue; }
        prof_add(2, b, b);
        break;
    }
    if (last) { prof_add(1, last, last); prof_dom++; }
}
static int prof_cmp(const void *a, const void *b) { return ((ProfRow *)b)->n - ((ProfRow *)a)->n; }
static void prof_dump(void) {
    int t, i;
    struct itimerval off = {{0, 0}, {0, 0}};
    setitimer(ITIMER_PROF, &off, NULL);
    fprintf(stderr, "prof: %d ms in the thread of scripts, of it %d in dom.js, %d without a function, %d in other threads\n", prof_all, prof_dom, prof_none, prof_other);
    for (t = 0; t < 3; t++) {
        qsort(prof_t[t], 8192, sizeof(ProfRow), prof_cmp);
        for (i = 0; i < (t == 2 ? 3000 : 40) && prof_t[t][i].n > (t == 2 ? 0 : 9); i++)
            fprintf(stderr, "prof%d: %d %s %s:%d %p\n", t, prof_t[t][i].n, prof_t[t][i].name[0] ? prof_t[t][i].name : "-", prof_t[t][i].file, prof_t[t][i].line, prof_t[t][i].key);
    }
}
void prof_start(JSRuntime *rt) {
    static int once;
    prof_thread = pthread_self();
    prof_rt = rt;
    if (!once++ && getenv("NE_PROF")) {
        struct sigaction sa = {0};
        struct itimerval on = {{0, 1000}, {0, 1000}};
        sa.sa_handler = prof_tick;
        sa.sa_flags = SA_RESTART;
        sigaction(SIGPROF, &sa, NULL);
        setitimer(ITIMER_PROF, &on, NULL);
        atexit(prof_dump);
    }
}
void prof_stop(JSRuntime *rt) { if (prof_rt == rt) prof_rt = NULL; }
'''
# start and stop with the runtime
m = re.search(r"\n(static )?JSRuntime \*JS_NewRuntime3\([^;{]*\{", s)
s = s[:m.start()] + "\nvoid prof_start(JSRuntime *rt); void prof_stop(JSRuntime *rt);" + s[m.start():]
a = re.search(r"\n(static )?JSRuntime \*JS_NewRuntime3\([^;{]*\{", s).start()
e = s.index("\n}\n", a)
body = s[a:e]
k = body.rindex("    return rt;")
s = s[:a] + body[:k] + "    prof_start(rt);\n" + body[k:] + s[e:]
a = s.index("\nvoid JS_FreeRuntime(JSRuntime *rt)\n{")
k = s.index("{", a) + 1
s = s[:k] + "\n    prof_stop(rt);" + s[k:]
tail = s.rindex("\n#if defined(__clang__)\n#pragma clang attribute pop")
s = s[:tail] + code + s[tail:]
open(p, "w").write(s)
print("profiler put in", file=sys.stderr)
