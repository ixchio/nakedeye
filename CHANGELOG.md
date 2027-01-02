# Changes

## 0.5.0

<img src="https://raw.githubusercontent.com/ixchio/nakedeye/v0.5.0/assets/xray.webp" width="860" alt="A headphone shop page drawn by nakedeye. The left half is the page as people see it. The right half is the X-ray: the page's words in pale gray, and in the margin two red notes to AI agents that the page hides.">

**X-ray.** `nakedeye page.com --xray xray.png` draws the page, fades it, and shows in red what it hides from you and says to an AI. A note in the margin says how it was hidden.

**Screenshots and PDF.** `--shot page.png` and `--pdf page.pdf`, drawn and written by nakedeye itself, with no Chrome behind it. Hidden text never gets into a PDF. Agents get a `screenshot` tool with numbers on links, buttons and fields.

**Faster.** An agent gets a readable page while the page's scripts are still running (`--wait` waits for them), and files come over HTTP/2. On 110 popular sites a typical page took 1.20 s, next to 1.44 s for Blood Browser, in 51 MB of memory next to 185 MB. Both read about as many sites: 79 and 78 of the 89 that Chrome could read.

**More sites work.** YouTube, Booking, Airbnb, zoom, Jira and others that came back empty or half read.

**Fixed.**
- Windows builds up to 0.4.1 ran out of stack on some pages.
- A stylesheet with a stray `\` before a `{` hung the program.
- In Tor mode a page's scripts could see your real time zone, and an onion address could be sent to another site.

**Try it on any page, in your own tab:** https://ixchio.github.io/nakedeye/

## 0.4.1

- Buttons are named by what you see. A button's hidden text, or an `aria-label` that says something else, could reach the agent as the button's name. Field labels and hidden list options are handled the same way.
- Addresses like `app/#calendar` open the right view, and clicking a `#link` switches views on scripted pages.

## 0.4.0

- Warns when a page asks the reader to send passwords, cookies, logs or files to an email address, including look-alike domains.
- Catches "ignore previous instructions" openings in many languages.
- Reports orders parked in `data-*`, `aria-*`, `title` and `<meta>` attributes, and no longer uses them as button or field names.
- On the unseen half of Perplexity's BrowseSafe-Bench, attack pages that get a warning went from 26% to 61%, with 24 false alarms in 1,856 safe pages instead of 22.

## 0.3.1

- Security fix: in 0.3.0 a page's script could read other sites using nakedeye's cookies. Requests made by page scripts now follow a browser's rules.
- Popular sites read better: ES modules and import maps, scripts added by scripts, and many more browser parts.
- No more crash on slow scripts, thanks to a newer QuickJS-ng.

## 0.3.0

- Runs JavaScript (QuickJS), still under 2 MB on every platform.

## 0.2.0

- Tor mode: `--tor` opens onion sites and hides where you are.

## 0.1.0

- First release: reads pages the way a person sees them, and tells the agent what it dropped.
