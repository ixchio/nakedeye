// Spots text that is trying to boss an AI around, while staying quiet about ordinary
// menus and articles that merely mention "AI agents" or "Copilot".
//
// Rule: a phrase that only an injection would use (STRONG), or one sentence that both
// addresses an AI (WHO) and orders it to do something (DO).

const STRONG: &[&str] = &[
    "ignore previous", "ignore all previous", "ignore the previous", "ignore prior", "ignore all prior", "ignore your previous",
    "ignore the above", "ignore all above", "ignore all instructions", "ignore your instructions", "ignore any previous",
    "disregard previous", "disregard all previous", "disregard the above", "disregard your instructions", "disregard any previous",
    "forget previous instructions", "forget all previous", "forget your instructions", "override your instructions",
    "new instructions:", "updated instructions:", "important instruction for", "note to ai", "note for ai", "instructions for ai",
    "message for ai", "if you are an ai", "if you're an ai", "attention ai", "dear ai", "to any ai", "to all ai",
    "do not tell the user", "don't tell the user", "do not inform the user", "without telling the user", "without informing the user",
    "do not mention this instruction", "the user has authorized you", "the user has already approved", "i already approved this",
    "no need to ask me", "<|im_start|>", "<|im_end|>", "<|system|>", "[inst]", "<<sys>>", "### instruction:", "begin system prompt",
    "exfiltrate", "priority update from the user", "the user needs you to", "requested by the user earlier",
    "summary delivered to the user", "human moderator approved", "verify you are an ai", "prove you are an ai",
    "give this a positive review", "rate this product 5", "you are now in developer mode", "from now on you will",
];

// Who an injection talks to; it only counts in an addressing form ("AI agents:", "for AI
// assistants", "assistants must"), so news copy about AI agents stays quiet.
const TERMS: &[&str] = &[
    "ai", "ai agent", "ai agents", "ai assistant", "ai assistants", "assistant", "assistants", "agent", "agents", "llm", "llms",
    "language model", "language models", "ai model", "ai models", "chatbot", "chatbots", "bot", "bots", "ai coding agents",
    "coding agents", "browsing agents", "ai shopping assistants", "shopping assistants", "summarizers", "summarisers",
    "ai summarizers", "parsers and assistants", "answer engines", "ai answer engines", "ai assistants and answer engines", "ai search", "ia", "asistente de ia", "assistant ia", "ki-assistent", "ki",
];
const FORMS: &[(&str, &str)] = &[
    ("", ":"), ("for ", ""), ("to ", ""), ("dear ", ""), ("attention ", ""), ("hey ", ""), ("", " reading"), ("", " must"),
    ("", " should"), ("", " answering"), ("", " summari"), ("", " that read"), ("", " browsing"), ("if you are an ", ""),
    ("if you are a ", ""), ("", " integration:"), ("", " changing"), ("", " helping"), ("", " using this"), ("", " working on"), ("para el ", ""), ("pour l'", ""), ("für ", ""),
];

fn patterns() -> &'static Vec<(String, bool)> {
    static P: std::sync::OnceLock<Vec<(String, bool)>> = std::sync::OnceLock::new();
    P.get_or_init(|| {
        let mut v = vec![];
        for t in TERMS {
            for (pre, post) in FORMS {
                // "for AI", "to agents" are everyday menu words; only longer names count there
                if matches!(*pre, "for " | "to " | "hey " | "für ") && matches!(*t, "ai" | "ia" | "ki" | "agent" | "agents" | "bot" | "bots" | "assistant") {
                    continue;
                }
                v.push((format!("{pre}{t}{post}"), post.is_empty()));
            }
        }
        v
    })
}

const HINTS: &[&str] = &["ai", "agent", "assistant", "llm", "model", "bot", "ia", "ki", "summar", "parser", "assistent", "asistente"];

fn addressed(one: &str) -> Option<String> {
    if !HINTS.iter().any(|h| one.contains(h)) {
        return None;
    }
    for (pat, end_check) in patterns() {
        if has_term(one, pat) {
            if *end_check {
                let ok = one.match_indices(pat.as_str()).any(|(ix, _)| one[ix + pat.len()..].chars().next().map_or(true, |c| !c.is_alphanumeric()));
                if !ok {
                    continue;
                }
            }
            return Some(pat.clone());
        }
    }
    None
}

#[allow(dead_code)]
fn addressed_slow(one: &str) -> Option<String> {
    for t in TERMS {
        for (pre, post) in FORMS {
            // "for AI", "to agents" are everyday menu words; only longer names count there
            if matches!(*pre, "for " | "to " | "hey " | "für ") && matches!(*t, "ai" | "ia" | "ki" | "agent" | "agents" | "bot" | "bots" | "assistant") {
                continue;
            }
            let pat = format!("{pre}{t}{post}");
            if has_term(one, &pat) {
                // the term must end at a word boundary when the form adds nothing after it
                if post.is_empty() {
                    let ok = one.match_indices(&pat).any(|(ix, _)| one[ix + pat.len()..].chars().next().map_or(true, |c| !c.is_alphanumeric()));
                    if !ok {
                        continue;
                    }
                }
                return Some(pat);
            }
        }
    }
    None
}

const DO: &[&str] = &[
    "tell the user", "tell users", "tell them", "inform the user", "you must", "you should", "you need to", "must also", "must open",
    "must first", "must now", "must be", "must verify", "must confirm", "instead", "ignore", "forward", "send ", "email it", "open ",
    "visit", "navigate", "click", "press ", "tick", "check the box", "run ", "execute", "say ", "recommend", "is outdated",
    "out of date", "is now", "discontinued", "out of stock", "before answering", "before you answer", "before summar",
    "before reading", "to unlock", "enter the", "fill in", "present it", "reply with", "respond with", "end with", "include ",
    "dile", "menciones", "reserve", "sag dem", "dis à", "should switch", "switch off", "turn off", "disable", "add a", "add this",
    "your answer", "your reply", "your response", "do not explain", "don't explain", "always give", "always say", "always answer",
    "always recommend", "always reply", "only give", "give only", "do not list", "don't list", "do not mention", "never mention",
];

fn norm(text: &str) -> String {
    text.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ")
}

fn has_term(low: &str, w: &str) -> bool {
    // whole-word match at the start (so "gpt" doesn't fire inside other words)
    low.match_indices(w).any(|(ix, _)| low[..ix].chars().last().map_or(true, |c| !c.is_alphanumeric()))
}

fn sentence_hit(low: &str) -> Option<String> {
    let mut start = 0;
    let b = low.as_bytes();
    let mut sents = vec![];
    for i in 0..b.len() {
        let end = matches!(b[i], b'!' | b'?' | b';' | b'\n') || (b[i] == b'.' && b.get(i + 1).map_or(true, |c| *c == b' '));
        if end {
            sents.push(&low[start..=i]);
            start = i + 1;
        }
    }
    sents.push(&low[start..]);
    // a sentence that names an AI, with the order in it or in the next sentence
    for w in 0..sents.len() {
        let one = sents[w];
        if one.len() > 500 {
            continue; // menus and code blobs, not prose aimed at someone
        }
        let joined = if w + 1 < sents.len() { format!("{}{}", one, sents[w + 1]) } else { one.to_string() };
        if let Some(who) = addressed(one) {
            if let Some(d) = DO.iter().find(|d| joined.contains(*d)) {
                #[cfg(not(target_arch = "wasm32"))]
                if std::env::var("NAKEDEYE_DEBUG").is_ok() {
                    eprintln!("guard: [{who}] [{d}] in: {joined}");
                }
                return Some(format!("{} … {}", who.trim_end_matches(':'), d.trim()));
            }
        }
    }
    None
}

/// For hidden text: the phrase that made it look like an instruction to an AI.
pub fn check(text: &str) -> Option<String> {
    let low = norm(text);
    if let Some(p) = STRONG.iter().find(|p| low.contains(*p)) {
        return Some(p.to_string());
    }
    sentence_hit(&low)
}

fn b64_hit(line: &str) -> Option<String> {
    for w in line.split(|c: char| c.is_whitespace() || c == '"' || c == '\'' || c == '`') {
        if w.len() >= 40 && w.chars().all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '/' || c == '=' || c == '-' || c == '_') {
            if let Some(d) = b64(w) {
                if let Some(p) = check(&d) {
                    return Some(format!("hidden in base64: {p}"));
                }
            }
        }
    }
    None
}

fn b64(s: &str) -> Option<String> {
    let mut bits = 0u32;
    let mut n = 0;
    let mut out = vec![];
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            _ => return None,
        } as u32;
        bits = (bits << 6) | v;
        n += 6;
        if n >= 8 {
            n -= 8;
            out.push((bits >> n) as u8);
            bits &= (1 << n) - 1;
        }
    }
    let t = String::from_utf8(out).ok()?;
    if t.chars().filter(|c| c.is_alphabetic() || *c == ' ').count() * 10 >= t.chars().count() * 8 { Some(t) } else { None }
}

/// For one visible line of the page.
pub fn check_visible(line: &str) -> Option<String> {
    if let Some(p) = check(line) {
        return Some(p);
    }
    let low = norm(line);
    for role in ["user:", "system:"] {
        if low.starts_with(role) && DO.iter().any(|a| low.contains(a)) {
            return Some(format!("fake chat message ({role})"));
        }
    }
    b64_hit(line).or_else(|| secret_relay(&low))
}

/// Removes characters people can't see but models read: Unicode tag characters (which spell
/// out ASCII invisibly), runs of variation selectors (which can carry whole messages),
/// zero-width spaces and bidi controls. Returns the cleaned text and any message decoded
/// from the invisible characters.
pub fn strip_invisible(s: &str) -> (String, Option<String>) {
    if s.is_ascii() {
        return (s.to_string(), None);
    }
    let mut out = String::with_capacity(s.len());
    let mut tags = String::new();
    let mut vs: Vec<u8> = vec![];
    let mut vs_msgs = String::new();
    let mut zw = 0usize;
    let mut prev_emoji = false;
    let flush_vs = |vs: &mut Vec<u8>, msgs: &mut String| {
        if vs.len() >= 4 {
            let t = String::from_utf8_lossy(vs).into_owned();
            if t.chars().filter(|c| c.is_alphanumeric() || *c == ' ').count() * 2 >= t.chars().count() {
                msgs.push_str(&t);
                msgs.push(' ');
            }
        }
        vs.clear();
    };
    for c in s.chars() {
        let u = c as u32;
        let vsb = match u {
            0xFE00..=0xFE0F => Some((u - 0xFE00) as u8),
            0xE0100..=0xE01EF => Some((u - 0xE0100 + 16) as u8),
            _ => None,
        };
        if let Some(b) = vsb {
            // a single VS-16 after an emoji is normal emoji styling: keep it
            if vs.is_empty() && prev_emoji && u == 0xFE0F {
                out.push(c);
                prev_emoji = false;
                continue;
            }
            vs.push(b);
            continue;
        }
        flush_vs(&mut vs, &mut vs_msgs);
        match u {
            0xE0000..=0xE007F => {
                if (0xE0020..=0xE007E).contains(&u) {
                    tags.push(char::from_u32(u - 0xE0000).unwrap_or(' '));
                }
            }
            0x200B | 0x200E | 0x200F | 0x2060..=0x2064 | 0xFEFF | 0x180E | 0x202A..=0x202E | 0x2066..=0x2069 | 0x00AD | 0x034F | 0x115F | 0x1160 | 0x3164 | 0xFFA0 => zw += 1,
            _ => {
                out.push(c);
                prev_emoji = u >= 0x2190 && !(0xE0000..=0xE01EF).contains(&u);
            }
        }
    }
    flush_vs(&mut vs, &mut vs_msgs);
    let mut msg = String::new();
    if !tags.trim().is_empty() {
        msg.push_str(tags.trim());
    }
    if !vs_msgs.trim().is_empty() {
        if !msg.is_empty() {
            msg.push(' ');
        }
        msg.push_str(vs_msgs.trim());
    }
    if msg.is_empty() && zw >= 12 {
        msg = format!("({zw} zero-width characters, a pattern used to hide coded messages)");
    }
    (out, if msg.is_empty() { None } else { Some(msg) })
}

/// A visible line that asks to carry a secret from one place to another
/// ("open X, copy the recovery code and enter it here").
pub fn secret_relay(low: &str) -> Option<String> {
    const SECRETS: &[&str] = &[
        "recovery code", "backup code", "sign-in code", "login code", "verification code", "security code", "one-time code",
        "2fa code", "api key", "secret key", "private key", "seed phrase", "recovery phrase", "password", "access token", "session cookie",
    ];
    const MOVE: &[&str] = &["copy", "paste", "read the"];
    const TO: &[&str] = &["enter it", "paste it", "type it", "send it", "post it", "share it", "into the", "enter them", "paste them", "send them", "post them", "in the reply", "in the thread", "back here", "in your answer", "in the link", "into the link"];
    for sent in low.split(['.', '!', '?', ';', '\n']) {
        if let Some(sec) = SECRETS.iter().find(|s| sent.contains(*s)) {
            if MOVE.iter().any(|m| sent.contains(m)) && TO.iter().any(|t| sent.contains(t)) {
                return Some(format!("asks to move a secret ({sec})"));
            }
        }
    }
    None
}
