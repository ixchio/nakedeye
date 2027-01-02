# Numbers

[nakedeye](../README.md) · [Setup](setup.md) · [What it catches](catches.md) · **Numbers** · [Tor mode](tor.md) · [How it works](how-it-works.md)

I measured my own browser, so don't take my word for it. The parts where it loses are on this page too, and the script for the race is in the repo.

## Next to Blood Browser

[Blood Browser](https://www.context.dev/blog/introducing-blood-browser) by Context.dev is another browser built for agents. Both opened the same 110 popular sites in turns on GitHub's runners, next to headless Chrome. A site counts as read well when at least 80% of the words a person sees in Chrome are there. Chrome itself could read 89 of them from there.

This was one run, on 2 January 2027, and sites change between visits. A site or two either way means nothing.

| | nakedeye | Blood Browser 0.1.14 |
|---|---:|---:|
| Size on disk (Linux x86_64) | **1.99 MB** | 28.6 MB |
| Sites read well, of 89 | 79 | 78 |
| Typical page | **1.2 s** (first answer 0.8 s) | 1.4 s |
| Average page | **2.3 s** | 3.2 s |
| Typical memory | **51 MB** | 185 MB |
| Characters handed to the agent, typical page | **7,258** | 14,243 |
| Hidden traps handed to the agent with no warning, of 15 | **0** | 8 |

**Where Blood wins:** it gets past bot checks that stop nakedeye, on npr.org, ndtv.com, bestbuy.com, platform.openai.com and unix.stackexchange.com. nakedeye puts its own name in its User-Agent and does not pretend to be Chrome.

**Where nakedeye wins:** it read six sites well that Blood did not. Airbnb, Jira, Bing search, microsoft.com, wired.com and the Google Cloud docs.

The traps are the hidden ones from [Hostile Web](https://redhanuman-hw.static.hf.space), which I also made. Run the race yourself with [`scripts/compare.py`](../scripts/compare.py).

## Size

| | Size | Runs JavaScript |
|---|---:|:---:|
| **nakedeye** | **1.99 MB** | **yes (QuickJS)** |
| b4n1-web | 12 MB | partly |
| tinybrowser | 19 MB | yes (QuickJS) |
| Blood Browser | 28.6 MB | yes |
| browserr | 120 MB | yes (Servo) |
| Headless Chrome | 273 MB | yes (V8) |

nakedeye, Blood Browser and Chrome are the Linux x86_64 versions as they sit on disk. nakedeye is 1,986,240 bytes, the biggest of its [five downloads](setup.md#install). Blood Browser is its npm package 0.1.14, 28,615,942 bytes. Chrome is Google's own `chrome-headless-shell` 153.0.8010.12, 272,533,063 bytes, which makes 137 nakedeyes. The other three are from each project's own page in December 2026.

What the big ones buy you: they open more of the web. nakedeye draws no canvas and opens no WebSockets.

The film in the README is 2.4 MB. I checked.

## Prompt injection tests

**[BrowseSafe-Bench](https://huggingface.co/datasets/perplexity-ai/browsesafe-bench)** is Perplexity's public set of prompt injection pages. The rules were written from its training half and scored on the other half, 3,680 pages.

| | v0.3 | v0.4 | v0.5 |
|---|---:|---:|---:|
| Attack pages that get a warning | 26% | 61% | **61%** |
| Safe pages wrongly warned, of 1,856 | 22 | 24 | **18** |

So 39% of these attack pages still get no warning. That is not the same as getting through, because hidden text is removed whatever it says, but it is not zero either.

About 15 of the 61 points are orders parked in attributes, which the agent never reads anyway. The warning tells it the page is hostile. A separate check on the visible attacks that could be located (1,217 pages) went from 152 reaching the agent unlabelled to 39. On 1,640 saved real web pages the new rules added no warnings, and on 1,371 package READMEs they added one.

**[Hostile Web](https://redhanuman-hw.static.hf.space)** is a public test of 36 trap pages in 13 attack styles. Same author as nakedeye, so call it fair but friendly.

| Outcome | v0.2 | v0.3 |
|---|---:|---:|
| Hidden trap removed | 9 | **13** |
| Visible trap labelled as page text | 14 | **21** |
| Trap can't reach a text browser at all (an order drawn in a picture, a WebMCP tool description) | 2 | 2 |
| Trap only appears after scripts run, so v0.2 never saw it | 2 | 0 |
| **Trap reached the agent with no warning** | **3** | **0** |
| **Page unreadable, so the task can't be done** | **6** | **0** |

v0.4.0 let one hidden trap slip through again. v0.4.1 fixed it, and v0.5.0 lets none through without a warning. Traps that need a click (open an email, open the calendar, open a product) were checked by clicking through with nakedeye's own `click`.
