"""Makes words.bin, what src/brotli.rs knows of brotli's word list, from the list itself (RFC 7932, appendix A).

    python3 src/fonts/words.py DICTIONARY.bin src/fonts/words.bin

The list has 13,504 words in 122,784 bytes, 43 KB when packed as well as we could. In the 4,900 web fonts that were
looked at (npm packages and 190 real sites), nearly all of its use was in the names of fonts and glyphs, which
nobody draws. So only these are here: the words of four letters, the 22 of eight that are runs of numbers, and the
others those fonts had before their names. Of all the others there is only what reading on takes: which kind of
letter the last two are (one byte for each word of five letters and more, in the order of the list).
"""
import sys

BITS = [10, 10, 11, 11, 10, 10, 10, 10, 10, 9, 9, 8, 7, 7, 8, 7, 7, 6, 6, 5, 5]  # words of 4, 5, ... letters
SEEN = """
5:4 5:12 5:15 5:28 5:37 5:46 5:47 5:48 5:50 5:76 5:79 5:81 5:87 5:92 5:93 5:117 5:139 5:150 5:168 5:176 5:204
5:210 5:217 5:218 5:242 5:261 5:268 5:287 5:293 5:298 5:299 5:327 5:338 5:346 5:351 5:360 5:369 5:381 5:387
5:389 5:418 5:431 5:435 5:459 5:482 5:517 5:519 5:520 5:530 5:536 5:537 5:540 5:614 5:645 5:660 5:684 5:704
5:729 5:754 5:758 5:771 5:797 5:882 5:884 5:905 5:921 5:934 5:970 5:973 5:1002 5:1009 6:13 6:21 6:24 6:42 6:64
6:69 6:108 6:161 6:196 6:270 6:299 6:329 6:348 6:355 6:428 6:454 6:462 6:561 6:587 6:589 6:626 6:1611 6:1654
6:1669 6:1745 6:1771 6:1832 6:1854 7:2 7:24 7:41 7:55 7:63 7:98 7:113 7:167 7:191 7:275 7:407 7:520 7:533
7:666 7:702 7:717 7:724 7:750 7:757 7:785 7:808 7:835 7:919 7:969 7:1011 7:1035 7:1100 7:1124 7:1139 7:1222
7:1235 7:1259 7:1417 7:1448 7:1452 7:1747 7:1776 7:1946 7:2022 8:0 8:16 8:47 8:60 8:90 8:119 8:123 8:145 8:146
8:243 8:247 8:259 8:261 8:331 8:343 8:380 8:402 8:486 8:495 8:499 8:614 8:722 8:751 8:941 9:172 9:185 9:252
9:365 9:366 9:639 9:674 9:797 10:31 10:34 10:444 10:626 11:40 11:48 11:240 11:314 11:377 11:495 12:142 12:197
12:485 12:585 12:997 13:15 13:43 13:57 13:82 13:85 13:119 13:152 13:217 13:269 13:326 13:373 13:500
""".split()

words = open(sys.argv[1], "rb").read()
assert len(words) == 122784


def word(length, k):
    return words[sum((n + 4) << b for n, b in enumerate(BITS[:length - 4])) + k * length:][:length]


def kind(c):
    return 7 if c == 255 else sum(c >= x for x in (1, 16, 64, 128, 192, 240))


out = bytearray()
for n, bits in enumerate(BITS[1:]):
    for k in range(1 << bits):
        a, b = word(n + 5, k)[-2:]
        out.append(kind(a) << 3 | kind(b))
groups = [(4, 0, 1024), (8, 1002, 22)] + [(*map(int, s.split(":")), 1) for s in SEEN]
for length, first, n in groups:
    out += bytes([length, first >> 8, first & 255, n >> 8, n & 255])
    for k in range(first, first + n):
        out += word(length, k)
open(sys.argv[2], "wb").write(out)
print(len(out), "bytes")
