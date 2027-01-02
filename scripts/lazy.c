/* Functions of a page's scripts are read when something calls them.

   scripts/tune.py puts these parts into QuickJS, the script engine. A page's scripts hold far more
   functions than it ever calls. In a long script, the body of a function is only looked over at
   first: for where it ends, and for the names in it, as those are all it can take from the
   functions around it. Everything else waits until its first call. */

//@ types
/* The text of a script, which all functions in it share. */
typedef struct JSScript {
    int ref_count;
    uint32_t len;
    uint8_t text[];
} JSScript;

#define LAZY_SCRIPT 4000    /* shorter scripts are read at once, with all mistakes in them */
#define LAZY_LEAST 60       /* and so are functions that take no longer than looking them over */

//@ skip
#define SKIP_HAS_SEMI       (1 << 0)
#define SKIP_HAS_ELLIPSIS   (1 << 1)
#define SKIP_HAS_ASSIGNMENT (1 << 2)
#define SKIP_HAS_DEFAULT    (1 << 3)    /* a '=' right inside the brackets */
#define SKIP_HAS_BRACKETS   (1 << 4)    /* others inside */
#define SKIP_ONE            (1 << 8)    /* how many parameters are in front of that, times this */

typedef struct Names {
    DynBuf at;          /* where each name is in the script */
    uint32_t seen[256]; /* the same by what it is, so that most come up only once */
} Names;

static const uint8_t *js_skip_space(const uint8_t *p)
{
    while (lre_is_space_byte(*p))
        p++;
    return p;
}

/* Whether a '/' at p begins a regular expression. 'last' is the character before it, or 'a' after a
   name, '0' after a value; 'paren' is where the ( of the last ) is. */
static bool js_regexp_starts(JSParseState *s, const uint8_t *p, int last, const uint8_t *paren)
{
    const uint8_t *q;
    JSAtom atom;

    if (last == '0' || last == ']')
        return false;
    if (last != 'a' && last != ')')
        return true;
    p = last == 'a' ? p : paren;
    while (lre_is_space_byte(p[-1]))
        p--;
    for (q = p; lre_is_id_continue_byte(q[-1]); q--)
        continue;
    atom = __JS_FindAtom(s->ctx->rt, (const char *)q, p - q, JS_ATOM_TYPE_STRING);
    JS_FreeAtom(s->ctx, atom);
    if (last == ')')
        return atom == JS_ATOM_if || atom == JS_ATOM_while || atom == JS_ATOM_for || atom == JS_ATOM_with;
    return (atom > JS_ATOM_true && atom < JS_ATOM_super && atom != JS_ATOM_this) ||
        atom == JS_ATOM_yield || atom == JS_ATOM_await;
}

/* From the bracket at p to behind the one that closes it. NULL if there is none or, with 'names',
   if the code between them had better be read right away. */
static const uint8_t *js_skip(JSParseState *s, const uint8_t *p, int *pbits, Names *names)
{
    const uint8_t *open[256], *q, *paren = p;
    int level = 0, last = 0, bits = 0, c;
    uint32_t h, *seen;

    for (;;) {
        c = *p;
        if (lre_is_id_continue_byte(c)) {
            q = p;
            h = 0;
            do {
                h = h * 31 + c;
                c = *++p;
            } while (lre_is_id_continue_byte(c));
            if (last == '.' || is_digit(*q)) {
                last = '0';
                continue;
            }
            last = 'a';
            if (names) {
                seen = &names->seen[h % countof(names->seen)];
                if (*seen && !memcmp(s->buf_start + *seen, q, p - q) &&
                    !lre_is_id_continue_byte(s->buf_start[*seen + (p - q)]))
                    continue;
                if (p - q == 5 && !memcmp(q, "super", 5))
                    goto fail;
                if (p - q == 4 && !memcmp(q, "eval", 4))
                    goto fail;
                *seen = q - s->buf_start;
                dbuf_put_u32(&names->at, *seen);
            }
            continue;
        }
        p++;
        switch (c) {
        case ' ':
        case '\n':
        case '\r':
        case '\t':
        case '\f':
        case '\v':
            continue;
        case '(':
        case '[':
        case '{':
            if (level == countof(open))
                goto fail;
            if (level)
                bits |= SKIP_HAS_BRACKETS;
            open[level++] = p - 1;
            break;
        case ')':
        case ']':
        case '}':
            q = open[--level];
            if (*q == '$' && c == '}') {
                c = '`';
                goto text;
            }
            if ((*q ^ c) > 7)
                goto fail;
            if (!level) {
                if (last != *q && last != ',' && !(bits & (SKIP_HAS_ELLIPSIS | SKIP_HAS_DEFAULT)))
                    bits += SKIP_ONE;
                *pbits = bits;
                return p;
            }
            paren = q;
            break;
        case '"':
        case '\'':
        case '`':
        text:
            for (;;) {
                int d = *p++;
                if (d == c)
                    break;
                if (d == '\\' && p < s->buf_end) {
                    if (*p++ == '\r' && *p == '\n')
                        p++;
                } else if (d == '$' && c == '`' && *p == '{') {
                    c = '(';
                    p++;
                    if (level == countof(open))
                        goto fail;
                    open[level++] = p - 2;
                    break;
                } else if (d == '\n' ? c != '`' : p > s->buf_end) {
                    goto fail;
                }
            }
            if (c != '(')
                c = '0';
            break;
        case '/':
            if (*p == '/') {
                while (*p != '\n' && *p != '\r' && p < s->buf_end)
                    p++;
                continue;
            }
            if (*p == '*') {
                for (p++; p[0] != '*' || p[1] != '/'; p++)
                    if (p >= s->buf_end)
                        goto fail;
                p += 2;
                continue;
            }
            if (js_regexp_starts(s, p - 1, last, paren)) {
                for (h = 0; *p != '/' || h; p++) {
                    if (*p == '\\')
                        p++;
                    else if (*p == '[')
                        h = 1;
                    else if (*p == ']')
                        h = 0;
                    if (*p == '\n' || p >= s->buf_end)
                        goto fail;
                }
                while (lre_is_id_continue_byte(*++p))
                    continue;
                c = '0';
            }
            break;
        case '=':
            if (*p == '>')
                p++;
            else if (*p == '=')
                while (*p == '=')
                    p++;
            else if (!strchr("+-*/%&|^<>!=?", p[-2]))
                bits |= level == 1 ? SKIP_HAS_ASSIGNMENT | SKIP_HAS_DEFAULT : SKIP_HAS_ASSIGNMENT;
            break;
        case ',':
            if (level == 1 && !(bits & (SKIP_HAS_ELLIPSIS | SKIP_HAS_DEFAULT)))
                bits += SKIP_ONE;
            break;
        case ';':
            if (level == 1)
                bits |= SKIP_HAS_SEMI;
            break;
        case '.':
            if (*p == '.' && p[1] == '.') {
                p += 2;
                c = ':';
                if (level == 1)
                    bits |= SKIP_HAS_ELLIPSIS;
            } else if (names && *p == 't' && p - s->buf_start > 4 && !strncmp((const char *)p - 4, "new.target", 10)) {
                goto fail;
            }
            break;
        case '+':
        case '-':
            if (last == c && p[-2] == c)
                c = '0';        /* ++ and --, mostly behind a value */
            else if (names && *p == '-' && p[1] == '>')
                goto fail;      /* may be the end of an HTML comment */
            break;
        case '<':
            if (names && *p == '!' && p[1] == '-' && p[2] == '-')
                goto fail;
            break;
        case 0:
            if (p > s->buf_end)
                goto fail;
            break;
        default:
            if (names && (c >= 0x80 || c == '\\' || c == '#'))
                goto fail;      /* names of another kind */
            break;
        }
        last = c;
    }
 fail:
    *pbits = bits;
    return NULL;
}

static int js_parse_skip_parens_token(JSParseState *s, int *pbits, bool no_line_terminator)
{
    int bits;
    const uint8_t *p = js_skip(s, s->token.ptr, pbits ? pbits : &bits, NULL);
    return p ? simple_next_token(&p, no_line_terminator) : TOK_EOF;
}

static void js_free_script(JSRuntime *rt, JSScript *script)
{
    if (script && !--script->ref_count)
        js_free_rt(rt, script);
}

static char *js_hold(JSParseState *s, const uint8_t *ptr, JSFunctionDef *fd)
{
    if (!fd->script) {
        fd->script = s->script;
        fd->script->ref_count++;
    }
    return (char *)ptr;
}


//@ put off
/* Goes behind a function without reading it, if that can wait. The present token is the ( of its
   parameters, or the only one's name. */
static bool js_put_off(JSParseState *s, JSFunctionDef *fd, const uint8_t *ptr)
{
    const uint8_t *p = s->token.ptr, *start = p, *q;
    Names names;
    int bits = SKIP_ONE, more;

    if (!s->lazy || fd->func_type > JS_PARSE_FUNC_METHOD)
        return false;
    js_dbuf_init(s->ctx, &names.at);
    memset(names.seen, 0, sizeof(names.seen));
    if (s->token.val != '(')
        p = s->buf_ptr;
    else if (!(p = js_skip(s, p, &bits, &names)))
        goto no;
    else if (!(bits & (SKIP_HAS_ASSIGNMENT | SKIP_HAS_BRACKETS)))
        names.at.size = 0;      /* just the names of the parameters: not to be looked for outside */
    p = js_skip_space(p);
    if (fd->func_type == JS_PARSE_FUNC_ARROW) {
        if (p[0] != '=' || p[1] != '>')
            goto no;
        p = js_skip_space(p + 2);
    }
    if (*p != '{' || !(p = js_skip(s, p, &more, &names)) || p - start < LAZY_LEAST)
        goto no;
    /* is it called on the spot? */
    q = js_skip_space(p);
    if (*q == ')')
        q = js_skip_space(q + 1);
    if (*q == '(' || (*q == '.' && (q[1] == 'c' || q[1] == 'a')))
        goto no;
    if (cpool_add(s, JS_UNDEFINED) < 0)
        goto no;
    fd->byte_code = names.at;
    fd->defined_arg_count = bits / SKIP_ONE;
    fd->asleep = start - ptr + 1;
    fd->in_module = s->is_module;
    fd->source = js_hold(s, ptr, fd);
    fd->source_len = p - ptr;
    for (q = s->buf_ptr; (q = memchr(q, '\n', p - q)); ) {
        s->eol = q++;
        s->line_start = q;
        s->line_num++;
    }
    s->mark = p;
    s->buf_ptr = p;
    return true;
 no:
    dbuf_free(&names.at);
    return false;
}

//@ names
/* Finds what each name in a function that was put off is in the functions around it. */
static void js_look_up_names(JSContext *ctx, JSFunctionDef *fd)
{
    DynBuf names = fd->byte_code, bc;
    size_t i, n;

    js_dbuf_init(ctx, &fd->byte_code);
    js_dbuf_init(ctx, &bc);
    for (i = 0; i < names.size; i += 4) {
        const uint8_t *p = fd->script->text + get_u32(names.buf + i);
        JSAtom atom;
        for (n = 1; lre_is_id_continue_byte(p[n]); n++)
            continue;
        /* (a name that the engine doesn't know by now can't be one of them) */
        atom = __JS_FindAtom(ctx->rt, (const char *)p, n, JS_ATOM_TYPE_STRING);
        if (atom == JS_ATOM_this || atom == JS_ATOM_arguments ? !fd->has_this_binding :
            atom > JS_ATOM_LAST_KEYWORD && !(fd->is_func_expr && atom == fd->func_name))
            resolve_scope_var(ctx, fd, atom, 0, OP_scope_get_var, &bc, NULL, NULL, 0);
        JS_FreeAtom(ctx, atom);
    }
    dbuf_free(&names);
    free_bytecode_atoms(ctx->rt, bc.buf, bc.size, false);
    dbuf_free(&bc);
}

//@ wake
static int js_same_closure(JSContext *ctx, JSFunctionDef *fd, JSFunctionBytecode *b)
{
    int i;

    if (!b->closure_var_count)
        return 0;
    fd->closure_var = js_malloc(ctx, b->closure_var_count * sizeof(*b->closure_var));
    if (!fd->closure_var)
        return -1;
    fd->closure_var_count = fd->closure_var_size = b->closure_var_count;
    for (i = 0; i < b->closure_var_count; i++) {
        fd->closure_var[i] = b->closure_var[i];
        fd->closure_var[i].closure_type = JS_CLOSURE_REF;
        fd->closure_var[i].var_idx = i;
        JS_DupAtom(ctx, b->closure_var[i].var_name);
    }
    return 0;
}

/* Reads a function that was put off. What it takes from outside is known by name, as for an eval. */
static JSValue js_read_now(JSContext *ctx, JSFunctionBytecode *b)
{
    JSParseState s1, *s = &s1;
    JSFunctionDef *fd, *fd1 = NULL;
    JSValue func = JS_EXCEPTION;
    const char *filename = JS_AtomToCString(ctx, b->filename);
    int i;

    if (!filename)
        return func;
    js_parse_init(ctx, s, (const char *)b->script->text, b->script->len, filename, b->line_num);
    s->script = b->script;
    s->lazy = s->waking = true;
    s->is_module = b->in_module;
    s->allow_html_comments = !b->in_module;
    s->buf_ptr = (const uint8_t *)b->source;
    s->eol = s->buf_ptr - b->col_num;
    s->line_start = s->eol + 1;
    for (i = b->asleep; --i > 0; )
        if (*s->buf_ptr++ == '\n') {
            s->line_num++;
            s->eol = s->buf_ptr - 1;
            s->line_start = s->buf_ptr;
        }
    s->mark = s->buf_ptr;
    fd = js_new_function_def(ctx, NULL, true, false, filename, b->line_num, b->col_num);
    if (fd) {
        s->cur_func = fd;
        fd->eval_type = JS_EVAL_TYPE_DIRECT;
        fd->is_strict_mode = b->is_strict_mode;
        fd->new_target_allowed = b->new_target_allowed;
        fd->super_call_allowed = b->super_call_allowed;
        fd->super_allowed = b->super_allowed;
        fd->arguments_allowed = b->arguments_allowed;
        push_scope(s);
        fd->body_scope = fd->scope_level;
        if (!js_same_closure(ctx, fd, b) && !next_token(s) &&
            !js_parse_function_decl2(s, b->func_type, b->func_kind, b->func_name, (const uint8_t *)b->source,
                                     b->line_num, b->col_num, JS_PARSE_EXPORT_NONE, &fd1) &&
            !js_same_closure(ctx, fd1, b))
            func = js_create_function(ctx, fd1);
        js_free_function_def(ctx, fd);
    }
    free_token(s, &s->token);
    JS_FreeCString(ctx, filename);
    return func;
}

/* Called before a function runs for the first time. The one that was put off stays where the
   function around it keeps it, to make more of the same. */
static JSFunctionBytecode *js_wake(JSObject *p)
{
    JSFunctionBytecode *b = p->u.func.function_bytecode, *full;
    JSContext *ctx = b->realm;

    if (JS_IsUndefined(b->cpool[0])) {
        JSValue func = js_read_now(ctx, b);
        if (JS_IsException(func))
            return NULL;
        b->cpool[0] = func;
    }
    full = JS_VALUE_GET_PTR(b->cpool[0]);
    JS_REF_COUNT(full)++;
    p->u.func.function_bytecode = full;
    JS_FreeValue(ctx, JS_MKPTR(JS_TAG_FUNCTION_BYTECODE, b));
    return full;
}
