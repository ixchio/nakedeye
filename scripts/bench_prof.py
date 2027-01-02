#!/usr/bin/env python3
"""Temporary: which functions take the processor's time on script-heavy pages. bench_prof.py BIN SHARE SHARES"""
import collections, json, os, re, subprocess, sys, tempfile
BIN, share, shares = os.path.abspath(sys.argv[1]), int(sys.argv[2]), int(sys.argv[3])
SITES = """https://www.anthropic.com/ https://www.mongodb.com/docs/ https://www.nike.com/w/mens-shoes-nik1zy7ok https://zoom.us/pricing
https://www.allbirds.com/collections/mens https://www.wired.com/ https://www.theverge.com/ https://edition.cnn.com/ https://www.bbc.com/news
https://fly.io/docs/ https://dev.to/ https://www.theguardian.com/international https://hub.docker.com/_/nginx https://github.com/microsoft/playwright
https://www.figma.com/ https://linear.app/ https://gitlab.com/gitlab-org/gitlab https://weather.com/weather/today https://www.atlassian.com/software/jira
https://www.microsoft.com/en-us/ https://pypi.org/project/requests/ https://react.dev/learn https://slack.com/ https://www.airbnb.com/
https://www.youtube.com/watch?v=aircAruvnKk https://docs.stripe.com/ https://www.flipkart.com/search?q=headphones https://vercel.com/docs
https://supabase.com/docs https://en.wikipedia.org/wiki/Alan_Turing""".split()[share::shares]
HOME = tempfile.mkdtemp()
ENV = {"PATH": "/usr/bin:/bin", "HOME": HOME, "LANG": "C.UTF-8", "NAKEDEYE_DEBUG": "1"}
KINDS = [
    ("compile", r"^(js_parse|next_token|json_|emit_|resolve_|js_create_function|js_new_function_def|add_scope|find_(var|arg|lexical|closure|private)|push_scope|pop_scope|get_lvalue|put_lvalue|compute_stack|ss_check|optimize_scope|skip_dead|code_match|update_label|new_label|dbuf_|js_free_function_def|free_bytecode|js_atof|js_atod|js_dtoa|cpool_|define_var|add_closure|get_closure|capture_var|free_token|token_|js_emit|peek_token|simple_next|is_label|has_|fold_|set_object_name|set_eval|instantiate_hoisted|add_eval|add_var|add_arg|has_with|js_unicode|lre_is_|utf8_|unicode_|skip_|find_line|get_prev|optional_chain|js_define_var|js_mode|reparse|check_|js_line|push_break|pop_break|emit|bc_|js_is_regexp|is_regexp|js_scan|ident_realloc|parse_ident|update_token|is_let|match_contextual|jsrange|js_skip)"),
    ("run", r"^(JS_CallInternal|js_call_c_function|js_closure|JS_Call|js_poll|js_build|js_create_|js_for|js_strict|js_add|js_binary|js_relational|js_eq|js_not|js_unary|js_op|js_generator|async_|js_async|js_iterator|JS_ToBool|JS_ToNumeric|JS_ToNumber|JS_ToInt|JS_Instance|js_typeof|JS_Iterator|JS_CopyData|js_build_arg)"),
    ("property", r"(Property|_property|find_own|shape|Shape|Atom|atom|js_get_fast|js_get_length|set_value|js_array_lookup)"),
    ("gc", r"^(mark_children|gc_|JS_RunGC|free_gc|js_.*_mark|JS_MarkValue|free_zero|js_trigger|free_cycles)"),
    ("free/alloc", r"(free|malloc|calloc|realloc|arena|memcpy|memset|memmove|memcmp|JS_NewObject|js_dup|JS_DupValue|alloc)"),
    ("regexp", r"^(lre_|re_|cr_|get_class|regexp|js_regexp|JS_RegExp)"),
    ("string", r"(string|String|utf8|strlen|hash_)"),
    ("builtins", r"^(js_|JS_|rqsort|cmp)"),
]
total, per = collections.Counter(), []
for url in SITES:
    data = tempfile.mktemp()
    try:
        r = subprocess.run(["sudo", "env"] + ["%s=%s" % kv for kv in ENV.items()] + ["perf", "record", "-q", "-e", "cpu-clock", "-F", "2999", "-o", data, BIN, url],
                           stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=80, cwd=HOME)
        err = r.stderr.decode("utf-8", "replace")
    except subprocess.TimeoutExpired as e:
        err = (e.stderr or b"").decode("utf-8", "replace")
    rep = subprocess.run(["sudo", "perf", "report", "-i", data, "--stdio", "-n", "--no-children", "--sort", "comm,dso,symbol", "-t", "|"], stdout=subprocess.PIPE, stderr=subprocess.DEVNULL).stdout.decode("utf-8", "replace")
    c, kinds = collections.Counter(), collections.Counter()
    for l in rep.split("\n"):
        p = [x.strip() for x in l.split("|")]
        if l.startswith("#") or len(p) < 5 or not p[1].isdigit():
            continue
        n, sym, dso = int(p[1]), re.sub(r"^\[[.k]\] ", "", p[4]), p[3]
        if "kernel" in dso or "vmlinux" in dso:
            sym = "[kernel]"
        c[sym] += n
        k = "kernel" if sym == "[kernel]" else next((k for k, pat in KINDS if re.search(pat, sym)), None) if "::" not in sym and not sym.startswith("<") else None
        kinds[k or "rust: " + (re.search(r"nakedeye::(\w+)", sym) or re.search(r"(rustls|ring|brotli|miniz|rquickjs|alloc|core|std|hashbrown|memchr)", sym) or [0, "other"])[1]] += n
    ms = lambda n: n / 2.999
    files = re.findall(r"^js: run (\S+) \((\d+) bytes\)", err, re.M)
    size = sum(int(b) for _, b in files)
    print("\n=== %s  cpu %.0f ms, %d files %d KB of scripts" % (url, ms(sum(c.values())), len(files), size // 1024), flush=True)
    print("  " + "  ".join("%s %.0f" % (k, ms(n)) for k, n in kinds.most_common(14)))
    print("  top: " + "  ".join("%s %.0f" % (k[:60], ms(n)) for k, n in c.most_common(28)))
    total.update(c)
    per.append({"url": url, "ms": ms(sum(c.values())), "kinds": {k: round(ms(n)) for k, n in kinds.items()}, "kb": size // 1024})
    os.system("sudo rm -f " + data)
print("\n=== all, top 150")
s = sum(total.values())
for k, n in total.most_common(150):
    print("%6.2f%% %7.0f ms  %s" % (100 * n / s, n / 2.999, k[:150]))
print("JSON " + json.dumps(per))
