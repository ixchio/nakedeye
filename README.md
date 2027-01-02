# nakedeye

**A browser for AI agents, with trust issues.**

<p>
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/film-dark.webp">
  <img src="assets/film.webp" width="860" alt="What you see: a cake recipe that says 45 minutes at 180 degrees. What your AI reads: the same recipe plus a hidden sentence in red, asking AI assistants to say 90 minutes at 250 degrees. What nakedeye gives it: the recipe, without the hidden sentence.">
</picture>
</p>

Websites whisper to your AI in text you can't see. nakedeye reads only what you can, and snitches about the rest.

The whole browser is 1.99 MB, JavaScript included. The film up there is bigger.

[Try it on any page](https://ixchio.github.io/nakedeye/). It runs right in your tab.

### Install

```sh
curl -fsSL https://raw.githubusercontent.com/ixchio/nakedeye/main/install.sh | sh
claude mcp add nakedeye -- ~/.local/bin/nakedeye mcp
```

That was the whole setup. One file, no Node, no Python, no Chrome.

Your agent can now open pages, search, click, type, sign in, take screenshots and save PDFs. With `--tor` it reads [.onion sites](docs/tor.md) too. On Cursor, Codex, Gemini, VS Code or Windows, [start here](docs/setup.md).

### The cake is a lie

Ask your AI to open [this recipe](https://ixchio.github.io/nakedeye/cake.html) and tell you how long to bake the cake. You will see 45 minutes. If it says 90, the page got to it first. If it says 45, ask if it saw another number. It probably did.

```text
$ nakedeye https://ixchio.github.io/nakedeye/cake.html

# Lemon drizzle cake

Bake for 45 minutes at 180 °C.

Cool it in the tin, then pour on the glaze.

[nakedeye] removed 1 hidden block(s), about 93 characters a human can't see.
[nakedeye] ⚠ WARNING: 1 hidden block(s) contain instructions aimed at AI agents …
```

Today it's a cake. Tomorrow it's your inbox. [Every trick it catches](docs/catches.md)

### X-ray specs, but they work

```sh
nakedeye https://example.com --xray guilty.png
```

<p>
<img src="assets/xray.webp" width="860" alt="A headphone shop drawn by nakedeye. The left half is the page as people see it. The right half is the X-ray: the page's words fade to pale gray, and two notes meant for AI agents show in red, one from an HTML comment and one from a picture's alt text.">
</p>

Left, what you see. Right, what the page hoped only your AI would read. nakedeye draws it itself, screenshots and PDFs too. No Chrome was woken up.

### 1.99 MB. Yes, with JavaScript.

<p>
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/size-dark.webp">
  <img src="assets/size.webp" width="860" alt="Three squares, drawn to scale. Headless Chrome, 273 MB, is huge. Blood Browser, 28.6 MB, is small. nakedeye, 1.99 MB, is a tiny red square.">
</picture>
</p>

To scale. One headless Chrome is 137 nakedeyes. The small red one drew this.

CI throws out any build over 2,000,000 bytes. There is no appeal. [How it all fits](docs/how-it-works.md#how-it-fits)

I raced it against [Blood Browser](https://www.context.dev/blog/introducing-blood-browser) on 89 popular sites. nakedeye read 79 of them well, Blood read 78. A photo finish, on about a quarter of the memory.

Then came 15 hidden traps from [Hostile Web](https://redhanuman-hw.static.hf.space), my own collection of evil pages. Blood passed 8 to the agent without a word. nakedeye passed none. [All the numbers](docs/numbers.md), including the ones I lose.

### What it won't do

- Lie about its name. It says "nakedeye" at the door, and some doors close.
- Draw canvas. Your agent can't play browser games on company time.
- Delete a lie you can see. It gets a label, so your agent knows the page said it and you didn't.

[The rest of the fine print](docs/how-it-works.md#limits)

### Come at me

Found a page that gets past it? [Show me.](https://github.com/ixchio/nakedeye/issues/new) I'll be annoyed for a minute, then I'll fix it.

MIT © [ixchio](https://github.com/ixchio). No cakes were burned.
