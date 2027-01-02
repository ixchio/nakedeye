# How it works

[nakedeye](../README.md) · [Setup](setup.md) · [What it catches](catches.md) · [Numbers](numbers.md) · [Tor mode](tor.md) · **How it works**

```text
URL → HTTPS → HTML → scripts → CSS → what is on screen? → talking to an AI? → text for your agent
                                     └→ layout → painter → screenshot, X-ray, PDF
```

There is no Chrome behind it. JavaScript runs on QuickJS, encryption is rustls, unzipping is miniz_oxide. The rest is written for this one job, HTTP/2 and Brotli included:

- **HTML parser.** Forgiving: implied end tags, void elements, raw text for scripts and styles, entities. Small, and good enough for real pages.
- **CSS engine.** Selectors, specificity, `!important`, inheritance, `@media`, `@supports`, `@layer`, colours and lengths. Linked stylesheets are fetched in parallel.
- **Injection check.** It looks for phrases only an injection would use, a sentence that both addresses an AI and gives it an order, or a request to send private data to a mailbox. The full list is in [What it catches](catches.md).
- **Layout and painter.** Blocks, lines, floats, flexible boxes, grids and tables, with its own readers for fonts and for PNG, JPEG, GIF, WebP and SVG pictures, and its own PDF writer.

## JavaScript

Most of the web is drawn by scripts, so nakedeye runs them, inside the same file.

- **[QuickJS](https://github.com/quickjs-ng/quickjs)**, a complete and small JavaScript engine, runs the page's scripts in order, then `DOMContentLoaded`, `load`, timers, promises, `fetch` and `XMLHttpRequest`.
- **A mini page model** ([`src/dom.js`](../src/dom.js), about 52 KB packed) gives scripts the parts of the DOM that build content: elements, selectors, `innerHTML`, events, forms, `localStorage`, cookies, `history`, `URL`, observers.
- **The shield runs on the result.** Whatever the scripts built goes through the same check, so a trap that a script injects 3 seconds after load is caught like any other.
- **Clicks are real.** `click` fires the page's own handlers and `type` fires `input` and `change`, so carts, inboxes, tabs and search boxes work.
- **Answers early.** When a page already reads well as it comes, the agent gets it right away while its scripts go on, and `more` shows what they added. `--wait` waits for them instead.

Tested on small apps built with React 18, Vue 3, Alpine, jQuery and htmx.

### On a short leash

Scripts get no files, and no network except through nakedeye, under a browser's usual rules. A page cannot read another site unless that site allows it, cookies go only where a browser would send them, and a public page cannot reach your local network. In Tor mode those requests stay on the page's circuit.

Each script gets 3 seconds, and a page's scripts get at most 640 MB of memory. A runaway loop is stopped and the next script runs. If scripts wipe most of a page's text, you get the page as the server sent it. `--no-js` turns scripts off. In Tor mode they are off unless you add `--js`.

## How it fits

Mostly by being mean to bytes:

- Rust's standard library is rebuilt for size, and a panic stops the program on the spot instead of explaining itself. That alone saves 620 KB.
- The page model is stored compressed, and a script's functions are compiled only when they are first called.
- Trackers and ad scripts are never downloaded.
- On Windows it uses the system's own TLS instead of shipping one.

CI throws out any build over 2,000,000 bytes.

## Screenshots, X-ray, PDF

- **Screenshot.** The page with its own web fonts, color emoji and pictures. An agent gets it with numbers on links, buttons and fields, so it can go from the picture straight to `click`.
- **X-ray.** The page fades to a whisper and only the hidden words stay in ink: red for what is written to an AI, with a note in the margin that says how it was hidden, gray for the rest.
- **PDF.** Text you can search and copy, and links that work.

Text a person can't see is left out of screenshots and PDFs. The X-ray you take yourself shows it, on purpose. When an agent asks for the X-ray, it sees where the traps are, never what they say.

The [demo page](https://ixchio.github.io/nakedeye/) runs the same engine in your tab, painter and X-ray included, as a 0.9 MB WebAssembly module from the `wasm/` folder.

## Limits

- **JavaScript is a sandbox, not Chrome.** Canvas draws nothing, WebSockets and workers stay quiet, and scripts get rough element sizes. Big apps that lean on those can still come back thin. When scripts make a page worse, you get the server's HTML instead.
- **Not every site reads well.** In the [run with Blood Browser](numbers.md#next-to-blood-browser) 10 of 89 did not, mostly because of bot checks and sites that never answer. nakedeye gives its own name and does not sneak past them.
- **Pictures are close to Chrome's, not identical.** Some layouts shift, Arabic and Hebrew come out left to right with unjoined letters, and some Hindi vowel signs sit on the wrong side.
- **The shield has holes too.** They are listed under [What gets past it](catches.md#what-gets-past-it).

## Build it

```sh
cargo build --release                                              # about 3.4 MB
scripts/build-small.sh x86_64-unknown-linux-musl out/nakedeye      # the release build, under 2 MB
cargo test --release                                               # offline trap tests
cd wasm && cargo build --release --target wasm32-unknown-unknown   # the engine for the demo page
```

`build-small.sh` uses a pinned nightly to rebuild the standard library, and refuses anything over the limit.

## Next

- Use the drawn page to catch text covered by other elements
- Arabic, Hebrew and Hindi text in pictures
- A `--json` output and an HTTP API for agent frameworks
- A scorecard of popular agents on Hostile Web, with and without nakedeye

The built-in letters are subsets of Arimo, Tinos and Cousine (© 2010 Google Inc.) under the [SIL Open Font License](../src/fonts/OFL.txt).
