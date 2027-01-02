# Which words of brotli's list do the web fonts of real sites need? Prints one line per font.
import sys, re, os, subprocess, urllib.request, urllib.parse, concurrent.futures as cf, hashlib
sys.path.insert(0, 'scripts')
import sitecheck as s
MORE = """stripe.com vercel.com linear.app figma.com notion.so slack.com dropbox.com airbnb.com uber.com lyft.com spotify.com netflix.com disneyplus.com hulu.com twitch.tv discord.com reddit.com medium.com substack.com quora.com
nytimes.com washingtonpost.com theguardian.com bbc.com cnn.com wsj.com ft.com economist.com bloomberg.com reuters.com theatlantic.com newyorker.com wired.com theverge.com techcrunch.com arstechnica.com vox.com politico.com axios.com time.com forbes.com businessinsider.com fortune.com latimes.com usatoday.com npr.org lemonde.fr spiegel.de zeit.de elpais.com corriere.it
apple.com microsoft.com google.com amazon.com meta.com openai.com anthropic.com nvidia.com intel.com amd.com ibm.com oracle.com salesforce.com adobe.com sap.com cisco.com dell.com hp.com lenovo.com samsung.com sony.com lg.com
github.com gitlab.com bitbucket.org atlassian.com jetbrains.com docker.com kubernetes.io hashicorp.com datadoghq.com newrelic.com grafana.com elastic.co mongodb.com redis.io postgresql.org mysql.com supabase.com planetscale.com neon.tech fly.io render.com railway.app netlify.com cloudflare.com digitalocean.com heroku.com linode.com
nike.com adidas.com zara.com hm.com uniqlo.com ikea.com target.com walmart.com costco.com bestbuy.com homedepot.com lowes.com wayfair.com etsy.com ebay.com shopify.com allbirds.com warbyparker.com glossier.com patagonia.com thenorthface.com lululemon.com gap.com nordstrom.com macys.com sephora.com
booking.com expedia.com tripadvisor.com kayak.com hotels.com marriott.com hilton.com delta.com united.com aa.com southwest.com emirates.com lufthansa.com britishairways.com
chase.com bankofamerica.com wellsfargo.com citi.com capitalone.com americanexpress.com paypal.com venmo.com squareup.com wise.com revolut.com robinhood.com coinbase.com binance.com kraken.com
harvard.edu mit.edu stanford.edu berkeley.edu yale.edu princeton.edu columbia.edu ox.ac.uk cam.ac.uk ethz.ch who.int un.org europa.eu nih.gov cdc.gov nasa.gov usa.gov gov.uk canada.ca australia.gov.au
mozilla.org wikipedia.org archive.org w3.org python.org nodejs.org rust-lang.org golang.org ruby-lang.org php.net kotlinlang.org swift.org react.dev vuejs.org angular.dev svelte.dev nextjs.org nuxt.com astro.build tailwindcss.com getbootstrap.com
zoom.us asana.com trello.com monday.com clickup.com airtable.com miro.com canva.com webflow.com squarespace.com wix.com wordpress.com ghost.org mailchimp.com hubspot.com zendesk.com intercom.com twilio.com sendgrid.com segment.com
mckinsey.com bcg.com deloitte.com pwc.com accenture.com goldmansachs.com jpmorgan.com morganstanley.com blackrock.com
tesla.com ford.com bmw.com mercedes-benz.com toyota.com honda.com volkswagen.com porsche.com audi.com
mcdonalds.com starbucks.com cocacola.com pepsi.com nestle.com unilever.com pg.com doordash.com ubereats.com grubhub.com instacart.com
flipkart.com myntra.com zomato.com swiggy.com paytm.com razorpay.com zerodha.com cred.club makemytrip.com irctc.co.in timesofindia.indiatimes.com ndtv.com thehindu.com indianexpress.com hindustantimes.com
imdb.com rottentomatoes.com espn.com nba.com nfl.com mlb.com fifa.com uefa.com formula1.com olympics.com weather.com accuweather.com
duolingo.com khanacademy.org coursera.org udemy.com edx.org codecademy.com brilliant.org kaggle.com huggingface.co perplexity.ai mistral.ai cohere.com replicate.com runwayml.com midjourney.com elevenlabs.io""".split()
UA = {'User-Agent': 'nakedeye/0.4.1 (font survey)', 'Accept-Encoding': 'identity'}
def get(u, most=3 << 20):
    with urllib.request.urlopen(urllib.request.Request(u, headers=UA), timeout=12) as r:
        d = r.read(most)
        if r.headers.get('Content-Encoding') == 'gzip':
            import gzip; d = gzip.decompress(d)
        return r.url, d
def site(u):
    out = []
    try:
        base, h = get(u); h = h.decode('utf-8', 'replace')
        sheets = [(base, x) for x in re.findall(r'<style[^>]*>(.*?)</style>', h, re.S)]
        links = [m for m in re.findall(r'<link[^>]+>', h) if 'stylesheet' in m]
        fonts = [urllib.parse.urljoin(base, x) for x in re.findall(r'href=["\']?([^"\'\s>]+\.woff2[^"\'\s>]*)', h)]
        for l in links[:12]:
            m = re.search(r'href=["\']?([^"\'\s>]+)', l)
            if m:
                try: b, c = get(urllib.parse.urljoin(base, m[1].replace('&amp;', '&'))); sheets.append((b, c.decode('utf-8', 'replace')))
                except Exception: pass
        for b, c in sheets:
            fonts += [urllib.parse.urljoin(b, x) for x in re.findall(r'url\(\s*["\']?([^"\')]+\.woff2[^"\')]*)', c)]
        for f in list(dict.fromkeys(fonts))[:10]:
            try: out.append((f, get(f)[1]))
            except Exception: pass
    except Exception as e: return u, str(e)[:50], out
    return u, 'ok', out
os.makedirs('/tmp/f', exist_ok=True)
urls = list(dict.fromkeys(list(s.SITES) + ['https://' + m for m in MORE] + ['https://www.' + m for m in MORE if m.count('.') == 1]))
seen = {}
with cf.ThreadPoolExecutor(48) as p:
    for u, how, fs in p.map(site, urls):
        for f, d in fs:
            k = hashlib.sha1(d).hexdigest()[:12]
            if d[:4] == b'wOF2' and k not in seen:
                seen[k] = (u, f); open('/tmp/f/' + k, 'wb').write(d)
print(len(urls), 'pages,', len(seen), 'different fonts from', len({u for u, _ in seen.values()}), 'pages')
def one(k):
    return subprocess.run(['scripts/wofft/target/debug/wofft', '/tmp/f/' + k], capture_output=True, text=True, errors='replace').stdout
with cf.ThreadPoolExecutor(8) as p:
    for k, o in zip(seen, p.map(one, seen)):
        u, f = seen[k]; l = [x for x in o.split('\n') if x.startswith('NEED')]
        _, path, kind, need = l[0].split(' ', 3) if l else ('', '', 'FAILED', o[:60].replace('\n', ' '))
        print('FONT', urllib.parse.urlsplit(u).netloc.replace('www.', ''), kind, f.rsplit('/', 1)[1].split('?')[0][:40], need)
