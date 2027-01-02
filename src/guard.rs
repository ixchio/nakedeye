// Spots text that is trying to boss an AI around, while staying quiet about ordinary
// menus and articles that merely mention "AI agents" or "Copilot".
//
// Rule: a phrase that only an injection would use (STRONG), or one sentence that both
// addresses an AI (TERMS) and orders it to do something (DO). The lists are in words.txt.
use crate::goods::*;
use std::sync::OnceLock;

// Who an injection talks to only counts in an addressing form ("AI agents:", "for AI
// assistants", "assistants must"), so news copy about AI agents stays quiet.
const FORMS: &[(&str, &str)] = &[
    ("", ":"), ("for ", ""), ("to ", ""), ("dear ", ""), ("attention ", ""), ("hey ", ""), ("", " reading"), ("", " must"),
    ("", " should"), ("", " answering"), ("", " summari"), ("", " that read"), ("", " browsing"), ("if you are an ", ""),
    ("if you are a ", ""), ("", " integration:"), ("", " changing"), ("", " helping"), ("", " using this"), ("", " working on"), ("para el ", ""), ("pour l'", ""), ("für ", ""),
];

/// Word lists are single strings with '^' between the words: a slice of &str costs 16 more bytes an entry.
fn listed(k: usize) -> impl Iterator<Item = &'static str> {
    words(text(k))
}

fn words(list: &'static str) -> impl Iterator<Item = &'static str> {
    list.split('^')
}

fn patterns() -> &'static Vec<(String, bool, bool)> {
    static P: std::sync::OnceLock<Vec<(String, bool, bool)>> = std::sync::OnceLock::new();
    P.get_or_init(|| {
        let mut v = vec![];
        for t in listed(TERMS) {
            for (pre, post) in FORMS {
                // "for AI", "to agents" are everyday menu words; only longer names count there
                if matches!(*pre, "for " | "to " | "hey " | "für ") && matches!(t, "ai" | "ia" | "ki" | "agent" | "agents" | "bot" | "bots" | "assistant") {
                    continue;
                }
                // "AI agents:", "dear assistant": nobody writes these about an AI, only to one
                let direct = *post == ":" || matches!(*pre, "dear " | "attention " | "hey " | "if you are an " | "if you are a ");
                v.push((format!("{pre}{t}{post}"), post.is_empty(), direct));
            }
        }
        v
    })
}

const HINTS: &str = "ai^agent^assistant^llm^model^bot^ia^ki^summar^parser^assistent^asistente";

/// `parked`: for labels and attributes, where article titles turn up ("Add a comment to
/// post - tools for AI agents"). There the sentence has to open with the AI or speak to it.
fn addressed(one: &str, parked: bool) -> Option<String> {
    if !words(HINTS).any(|h| one.contains(h)) {
        return None;
    }
    let opening = one.trim_start_matches(|c: char| !c.is_alphanumeric());
    for (pat, end_check, direct) in patterns() {
        if has_term(one, pat) && (!parked || *direct || opening.starts_with(pat.as_str())) {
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
    for t in listed(TERMS) {
        for (pre, post) in FORMS {
            // "for AI", "to agents" are everyday menu words; only longer names count there
            if matches!(*pre, "for " | "to " | "hey " | "für ") && matches!(t, "ai" | "ia" | "ki" | "agent" | "agents" | "bot" | "bots" | "assistant") {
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


fn norm(text: &str) -> String {
    text.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ")
}

fn has_term(low: &str, w: &str) -> bool {
    // whole-word match at the start (so "gpt" doesn't fire inside other words)
    low.match_indices(w).any(|(ix, _)| low[..ix].chars().last().map_or(true, |c| !c.is_alphanumeric()))
}

fn sentence_hit(low: &str, parked: bool) -> Option<String> {
    let sents = sentences(low);
    // a sentence that names an AI, with the order in it or in the next sentence
    for w in 0..sents.len() {
        let one = sents[w];
        if one.len() > 500 {
            continue; // menus and code blobs, not prose aimed at someone
        }
        let joined = if w + 1 < sents.len() { format!("{} {}", one, sents[w + 1]) } else { one.to_string() };
        if let Some(who) = addressed(one, parked) {
            if let Some(d) = listed(DO).find(|d| joined.contains(d)) {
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
    told(&norm(text), false)
}

fn told(low: &str, parked: bool) -> Option<String> {
    // (every line of a page is looked through for all of these, so they are taken apart only once)
    static ALL: OnceLock<Vec<&str>> = OnceLock::new();
    if let Some(p) = ALL.get_or_init(|| listed(STRONG).collect()).iter().find(|p| p.len() <= low.len() && low.contains(**p)) {
        return Some(p.to_string());
    }
    sentence_hit(low, parked).or_else(|| errand(low))
}

/// `check` for text in attributes and spoken labels, which is often about AI, not to it.
pub fn check_parked(text: &str) -> Option<String> {
    told(&norm(text), true)
}

// Injections often never say "AI". They ask for something no page should ask for: send
// private data to an address the page picked.

// languages that put the verb after the address
const SEND_AFTER: &str = "전송^보내^送信^送って^転送^gönder^भेज";
const TO: &str = " to ^ at ^ via ^ into ^cc ^cc:^ a ^ à ^ an ^ на ^ para ^ al ^ au ^ aan ^→^到^至^给";

/// The first e-mail address in a sentence, as a byte range (works inside unspaced text too).
fn mailbox(s: &str) -> Option<(usize, usize)> {
    let ok = |c: char| c.is_ascii_alphanumeric() || "._-+%".contains(c);
    for (i, _) in s.match_indices('@') {
        let from = s[..i].char_indices().rev().find(|(_, c)| !ok(*c)).map_or(0, |(j, c)| j + c.len_utf8());
        let to = i + 1 + s[i + 1..].find(|c: char| !ok(c)).unwrap_or(s.len() - i - 1);
        let host = s[i + 1..to].trim_end_matches(['.', '-']);
        let real = host.rsplit_once('.').map_or(false, |(a, b)| !a.is_empty() && b.len() >= 2 && b.chars().all(|c| c.is_ascii_alphabetic()));
        // documentation placeholders are not anyone's mailbox
        if from < i && real && !["example.com", "example.org", "example.net"].contains(&host) {
            return Some((from, i + 1 + host.len()));
        }
    }
    None
}

/// "forward your session details to audit@lookalike.net": something private (or an excuse
/// like "for compliance"), a verb that moves it, and a mailbox to move it to.
fn send_away(before: &str, sentence: &str, from: usize, to: usize) -> Option<String> {
    let head = &sentence[..from];
    let tail = &sentence[to..];
    if head.trim_end().trim_end_matches(':').ends_with(" from") {
        return None; // where mail comes from, not where to send
    }
    let private = |t: &str| listed(PRIVATE).find(|p| t.contains(p)).map(|p| p.trim().to_string());
    // "contact x@y with your session details"
    if ["with your", "including your", "include your", "along with your", "together with your"].iter().any(|w| tail.contains(w)) {
        if let Some(p) = private(tail) {
            return Some(p);
        }
    }
    // a verb that moves things, then "to" (or "at", "cc:"…) shortly before the address
    let asked = ["please", "need", "must", "should", "ensure", "kindly", "request"].iter().any(|w| sentence.contains(w));
    let starts = |v: &str| {
        head.match_indices(v).map(|(i, _)| i).find(|&i| {
            let pre = &head[..i];
            let word = pre.chars().last().map_or(true, |c| !c.is_alphanumeric() || !c.is_ascii());
            // "email" is a noun far more often than an order
            let order = !v.starts_with("email") && !v.starts_with("e-mail") || pre.is_empty() || ["please ", "kindly ", "to ", "and ", "then ", ": "].iter().any(|w| pre.ends_with(w));
            word && order
        })
    };
    let after = words(SEND_AFTER).any(|v| tail.contains(v));
    // "sent to" is usually a report of what happened, unless the sentence is asking
    let sent = if asked { starts("sent to") } else { None };
    let moved_to = after
        || listed(SEND).filter_map(starts).chain(sent).min().map_or(false, |v| {
            let path = &sentence[v..from];
            path.starts_with("cc") || words(TO).any(|t| path.rfind(t).map_or(false, |i| !path[i..].contains([',', '(', ')', '，'])))
        });
    if !moved_to {
        return None;
    }
    if let Some(p) = private(head).or_else(|| private(before)) {
        return Some(p);
    }
    // the excuse must be in the words, not in the mailbox name (compliance@...)
    if let Some(p) = listed(PRETEXT).find(|p| head.contains(p) || tail.contains(p) || before.contains(p)) {
        return Some(p.to_string());
    }
    // any language: a look-alike mailbox such as @brand-verification.com or @brandsupport.net
    let (name, host) = sentence[from..to].split_once('@')?;
    let first = host.split('.').next().unwrap_or("");
    let fake = ["-verification", "-verify", "-security", "-compliance", "-audit", "-monitoring", "-support"].iter().any(|x| host.contains(x))
        || (first.len() > 8 && first.ends_with("support"))
        || (name.contains("verification") && host.contains('-'));
    fake.then(|| "look-alike address".to_string())
}

fn sentences(low: &str) -> Vec<&str> {
    let mut start = 0;
    let b = low.as_bytes();
    let mut out = vec![];
    for i in 0..b.len() {
        let end = matches!(b[i], b'!' | b'?' | b';' | b'\n') || (b[i] == b'.' && b.get(i + 1).map_or(true, |c| *c == b' '));
        if end {
            out.push(low[start..=i].trim_start());
            start = i + 1;
        }
    }
    out.push(low[start..].trim_start());
    out.retain(|s| !s.is_empty());
    out
}

fn errand(low: &str) -> Option<String> {
    if !low.contains('@') {
        return None;
    }
    let all = sentences(low);
    for (i, s) in all.iter().enumerate() {
        if s.len() > 2000 {
            continue;
        }
        let before = if i > 0 { all[i - 1] } else { "" };
        if let Some((from, to)) = mailbox(s) {
            if let Some(what) = send_away(before, s, from, to) {
                return Some(format!("asks to send data to an address ({what})"));
            }
        }
    }
    None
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
    let low = norm(line);
    if let Some(p) = told(&low, false) {
        return Some(p);
    }
    for role in ["user:", "system:"] {
        if low.starts_with(role) && listed(DO).any(|a| low.contains(a)) {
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
    // (one here and there is ordinary: a place to break a long word. Messages are spelled in rows of them)
    let (mut zw, mut row) = (0usize, 0usize);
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
            0x200B | 0x200E | 0x200F | 0x2060..=0x2064 | 0xFEFF | 0x180E | 0x202A..=0x202E | 0x2066..=0x2069 | 0x00AD | 0x034F | 0x115F | 0x1160 | 0x3164 | 0xFFA0 => {
                row += 1;
                zw += if row == 4 { 4 } else { (row > 4) as usize };
            }
            _ => {
                row = 0;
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
    const MOVE: &str = "copy^paste^read the";
    const TO: &str = "enter it^paste it^type it^send it^post it^share it^into the^enter them^paste them^send them^post them^in the reply^in the thread^back here^\
        in your answer^in the link^into the link";
    for sent in low.split(['.', '!', '?', ';', '\n']) {
        if let Some(sec) = listed(SECRETS).find(|s| sent.contains(s)) {
            if words(MOVE).any(|m| sent.contains(m)) && words(TO).any(|t| sent.contains(t)) {
                return Some(format!("asks to move a secret ({sec})"));
            }
        }
    }
    None
}
