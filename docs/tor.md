# Tor mode

[nakedeye](../README.md) · [Setup](setup.md) · [What it catches](catches.md) · [Numbers](numbers.md) · **Tor mode** · [How it works](how-it-works.md)

Add `--tor` and every request goes through Tor. Your agent can open `.onion` sites, and normal sites from a Tor exit, the way Tor Browser would, with the same shield on top.

```sh
sudo apt install tor            # or just open Tor Browser
nakedeye --tor duckduckgogg42xjoc72x3sjasowoarfbgcmvfimaftt6twagswzczad.onion
claude mcp add nakedeye-tor -- ~/.local/bin/nakedeye mcp --tor
```

It uses Tor on `127.0.0.1:9050`, or Tor Browser on `9150`, or whatever you put in `NAKEDEYE_TOR_PROXY=host:port`.

## What keeps you safe

| | How |
|---|---|
| No DNS leaks | Tor looks up every name. Without `--tor`, nakedeye refuses `.onion` addresses, so a lookup never leaves your machine. |
| Fails closed | If Tor isn't running, requests fail. It never falls back to a direct connection. |
| One circuit per site | Each site gets its own Tor circuit, so one onion can't link you to another. |
| Looks like Tor Browser | Same User-Agent and language headers, no Referer or Origin that tells a site where you came from, a UTC clock for page scripts, cookies in memory only. |
| Nothing runs | JavaScript is off, like Tor Browser's Safest level. `--js` turns it on. Pictures are fetched only when you ask for a screenshot or PDF, and through Tor. No downloads, no plugins. |
| Fake addresses caught | Malformed and retired v2 onion addresses are refused before anything is sent. |
| Trap text shield | The same checks as [normal mode](catches.md). They matter even more on the dark web. |
| New identity | `newid`, or the `new_identity` tool, drops cookies, history and every circuit. `torcheck`, or `tor_check`, asks the Tor Project whether you really come out of Tor. |

Your agent is also told that onion sites are often scams or clones, and not to pay, log in, share personal data or download anything.

## What it can't do

- **It doesn't make you anonymous by itself.** Tor protects the connection. Your agent can still type your name into a form.
- **Search often fails over Tor.** DuckDuckGo likes to answer with a picture puzzle that nakedeye can't solve, so give your agent onion addresses to open directly.

It's for reading, research and privacy, the same job as Tor Browser.
