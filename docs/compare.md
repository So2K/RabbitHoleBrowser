# Rendering compared with Chrome

Thirteen public pages, ordered from easiest to hardest to render, captured
above the fold in Google Chrome and in RabbitHole at the same viewport. The
pairs show rendering capability, not speed, and they are not a conformance
measure. Each note lists the differences that are visible at full size.

## Conditions

- Date: 2026-12-19, both browsers within about one hour of each other.
- RabbitHole 0.2.77 (`ebd53497`, the Windows CI build), command
  `rabbithole screenshot <URL> --width 1280 --height 800 --wait 25000` with a
  fresh profile for each page.
- Google Chrome 158.0.8127.108, `--headless=new`, `--window-size=1280,800`,
  `--virtual-time-budget=30000`, `--hide-scrollbars`, a fresh profile for each
  page, and the desktop Chrome user agent (not the headless one).
- Windows 11 x64, device scale 1, from a network in Spain. Chrome was set to
  Spanish (`--lang=es-ES`) because RabbitHole received Spanish pages on this
  machine; the sites that follow the language (Stripe, OpenStreetMap, Amazon)
  are in Spanish in both.
- RabbitHole was given 25 s after load and Chrome a 30 s virtual-time budget,
  so images, fonts and late scripts had settled in both.
- Pages are live. Content that changes from minute to minute (story order,
  counters, rotating banners) is not counted as a difference.
- Images are palette-reduced PNGs.

Sites that showed a cookie-consent wall or an anti-bot check to headless
Chrome from this network were left out, since the wall hides the page in both
browsers.

## Pages

### 1. Python documentation, tutorial index

Static documentation, one stylesheet.

| Chrome | RabbitHole |
|---|---|
| ![Python docs in Chrome](images/compare/docspython-chrome.png) | ![Python docs in RabbitHole](images/compare/docspython-rabbithole.png) |

Layout, sidebar, tip box and text match. The page asks for `hyphens: auto`;
RabbitHole hyphenates long words at line ends and this Chrome build does not,
so some lines break at different points.

### 2. Hacker News, front page

Table layout, no images, very little script.

| Chrome | RabbitHole |
|---|---|
| ![Hacker News in Chrome](images/compare/hn-chrome.png) | ![Hacker News in RabbitHole](images/compare/hn-rabbithole.png) |

Same layout, fonts and spacing. Only the story order and counts differ,
because the list changed between the two captures.

### 3. Wikipedia, article "Rabbit"

Server-rendered HTML, large stylesheet, infobox, fundraising banner.

| Chrome | RabbitHole |
|---|---|
| ![Wikipedia in Chrome](images/compare/wikipedia-chrome.png) | ![Wikipedia in RabbitHole](images/compare/wikipedia-rabbithole.png) |

Layout, header icons, infobox, photograph and banner match. The article uses
the generic `sans-serif` family, which RabbitHole renders with a wider font
than Chrome's Arial, so lines wrap earlier and two table-of-contents entries
take two lines.

### 4. MDN, CSS `display` property

Documentation site with web fonts, sticky sidebars and an embedded live
example.

| Chrome | RabbitHole |
|---|---|
| ![MDN in Chrome](images/compare/mdn-chrome.png) | ![MDN in RabbitHole](images/compare/mdn-rabbithole.png) |

Header, breadcrumbs, browser-support icons, code font, sidebars and the
interactive example match. The left sidebar is scrolled a few pixels
differently, and a few lines wrap at different words.

### 5. Rust, home page

Landing page with web fonts and full-width colour bands.

| Chrome | RabbitHole |
|---|---|
| ![Rust in Chrome](images/compare/rust-chrome.png) | ![Rust in RabbitHole](images/compare/rust-rabbithole.png) |

No visible differences beyond text anti-aliasing.

### 6. GitHub, repository rust-lang/rust

Server-rendered with a scripted application shell, SVG icons.

| Chrome | RabbitHole |
|---|---|
| ![GitHub in Chrome](images/compare/github-chrome.png) | ![GitHub in RabbitHole](images/compare/github-rabbithole.png) |

Header, tabs, file list, sidebar and icons match. Only text anti-aliasing and
a few truncation points differ.

### 7. ABC News (Australia), news front page

Script-rendered news site, web fonts, image cards.

| Chrome | RabbitHole |
|---|---|
| ![ABC News in Chrome](images/compare/abcau-chrome.png) | ![ABC News in RabbitHole](images/compare/abcau-rabbithole.png) |

Structure, images and headline fonts match. Small interface text (labels,
tags, timestamps) is larger in RabbitHole, so cards are taller and "Log in"
wraps inside its button. The ABC logo at the top left shows as large text
instead of the logo, and the "More" chevron is drawn larger.

### 8. NASA, home page

Large photographic hero, web fonts, dark header.

| Chrome | RabbitHole |
|---|---|
| ![NASA in Chrome](images/compare/nasa-chrome.png) | ![NASA in RabbitHole](images/compare/nasa-rabbithole.png) |

Hero image, headline and buttons match. The header is about 15 px taller in
RabbitHole because the "NASA+ LIVE" item wraps onto two lines, which pushes
the page down. The round thumbnail next to the live event is square.

### 9. Apple, home page

Large responsive layout, web fonts, SVG artwork, CSS animation.

| Chrome | RabbitHole |
|---|---|
| ![Apple in Chrome](images/compare/apple-chrome.png) | ![Apple in RabbitHole](images/compare/apple-rabbithole.png) |

Region banner, navigation and typography match, including the icons in the
country selector. Differences: the hero background is light pink in Chrome and
light grey in RabbitHole, and the gift artwork is pushed to the left edge and
cut off instead of centred above the headline.

### 10. Amazon, home page

Script-built carousel, many images, dense product cards.

| Chrome | RabbitHole |
|---|---|
| ![Amazon in Chrome](images/compare/amazon-chrome.png) | ![Amazon in RabbitHole](images/compare/amazon-rabbithole.png) |

Header, search bar, delivery notice and product cards are in the same places.
The carousel cards are narrower and shorter in RabbitHole, so part of a fifth
card and its play button show, and the row of cards below starts higher.

### 11. Linear, home page

Dark, design-heavy landing page with a scripted product mock-up.

| Chrome | RabbitHole |
|---|---|
| ![Linear in Chrome](images/compare/linear-chrome.png) | ![Linear in RabbitHole](images/compare/linear-rabbithole.png) |

Text, buttons and the product mock-up match. The floating panel at the bottom
of the mock-up sits higher and is wider in RabbitHole; it is animated, so part
of this is timing.

### 12. Stripe, home page

Animated gradient, web fonts, scrolling logo strip.

| Chrome | RabbitHole |
|---|---|
| ![Stripe in Chrome](images/compare/stripe-chrome.png) | ![Stripe in RabbitHole](images/compare/stripe-rabbithole.png) |

Headline, gradient artwork, buttons and cookie notice match. Two differences:
the "Inicia sesión" button in the header is a solid black box without its
text, and the strip of customer logos below the buttons is empty.

### 13. OpenStreetMap, map of Madrid

Web application: script-driven map tiles, controls and overlays.

| Chrome | RabbitHole |
|---|---|
| ![OpenStreetMap in Chrome](images/compare/osm-chrome.png) | ![OpenStreetMap in RabbitHole](images/compare/osm-rabbithole.png) |

Map tiles, labels, controls, scale bar and welcome panel match. The panel's
buttons are slightly taller in RabbitHole.

## Not included

The Guardian, AP News, NPR, Ars Technica, CNN, The Verge and Stack Overflow
showed a full-page or large cookie-consent dialog from this network (YouTube
and BBC did the same in an earlier attempt), and one news site showed an
anti-bot check, so they were left out.
