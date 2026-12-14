# MapsCtrl for Linux phones

A native GTK4/libadwaita version of [MapsCtrl](https://github.com/VoidedKN0X/MapsCtrl), the private,
offline maps and navigation app, for Linux phones (postmarketOS/Alpine, Phosh). Written in Rust, with
the Android app's Ctrl Tonal look. No Android runtime, no emulation.

MapsCtrl shows OpenStreetMap maps you download once, then works without a connection: search on the
phone, routes by car, moped, bike and on foot worked out on the phone, and turn-by-turn navigation with
spoken directions. It only goes online when you start a download, or when you ask for a public
transport route.

## Install on your phone (postmarketOS / Alpine, aarch64)

Download `MapsCtrl-Linux-<version>-aarch64-alpine.tar.gz` from the
[latest release](https://github.com/VoidedKN0X/MapsCtrl-Linux/releases/latest), then on the phone:

```sh
sudo apk add gtk4.0 libadwaita libshumate sqlite-libs gnome-keyring geoclue espeak-ng
tar xzf MapsCtrl-Linux-*-aarch64-alpine.tar.gz && cd MapsCtrl-Linux-*-aarch64-alpine
sh install.sh
```

`espeak-ng` gives spoken directions in English, Dutch, French and German. Without it MapsCtrl uses
Speech Dispatcher (`spd-say`) when installed, or Flite (English only).

## Features

Everything MapsCtrl for Android does, on a Linux phone:

- **Offline vector maps** of any country or region from download.mapsforge.org, drawn on the phone in
  MapsCtrl's own style (neutral greys, muted water and green, violet only for your route, the selected
  place and your position), with day and night colours that follow the theme or are fixed in Settings.
  The Mapsforge files are read by MapsCtrl's own reader and drawn by libshumate.
- **Downloads:** browse continents, countries and regions, download with progress (also with the
  window closed, with a "Downloading maps" notification), resume, check for updates, update, delete,
  see the space maps, search, routing and terrain data take, or import a Mapsforge `.map` file.
- **Offline search** by name, address, category and coordinates (decimal, degrees-minutes-seconds or
  `geo:` links), with quick buttons for food, fuel, charging, parking, groceries, hotels, pharmacies,
  cash, toilets and transport, and an **Open now** filter that reads OpenStreetMap opening hours offline.
- **Home and Work** for a one-tap route, and **recent searches** (stored encrypted with your saved
  places; clear them or switch them off in Settings).
- **Place sheet** with category, address, opening hours, phone, website and other details, and
  **Route to**, **Save**, **Share** (copies the place with a `geo:` link) and copy coordinates.
- **Routes by car, moped, bike and on foot** with BRouter (ported to Rust in `crates/brouter`, giving the
  same routes as BRouter itself), from your position, a place, coordinates or a point on the map. Routing
  data is downloaded per 5x5° tile from brouter.de only after MapsCtrl has shown the size.
- **Moped routes** for a Belgian class A moped (25 km/h), with MapsCtrl's own profile.
- **Route options:** avoid toll roads, motorways, unpaved roads and ferries, as far as each profile allows.
- **Stops on the way** (up to five, in the order you choose) and **other routes** to compare and pick.
- **Turn-by-turn navigation:** next-turn card with street names, arrival time, time and distance left,
  your speed, the road's **speed limit**, **speed camera warnings**, **spoken directions**,
  **rerouting**, stops said when reached, the map turned to your heading. The phone stays awake.
- **Public transport** with Transitous (online, only when you pick Transit): leave now, depart at or
  arrive by, journeys with walks, lines in their colours, platforms, changes and delays, drawn on the map.
- **Hillshading** from elevation tiles downloaded per map after confirming the size.
- **Saved places and tracks**, **track recording** (also with the screen off), **GPX import and
  export** with heights, **elevation profiles** of routes and tracks.
- **Follow a GPX track** like a route, with distance and time left, distance ridden, moving time,
  average and top speed, progress and the climb still ahead.
- **Over-speed alert** (beep through feedbackd and a spoken warning; on a moped never above 25 km/h).
- **Share your ETA with ntfy** while navigating (never your position), with a test message.
- **App lock**: app PIN of 6 to 12 digits, fingerprint through fprintd, lock-again timer, and "Forgot
  PIN?" that resets after your fingerprint confirms (deletes saved places, tracks and recent searches).
- **Back up and restore settings** to a JSON file, showing what changes first, never weakening privacy.
- **Opens `geo:` links** from other apps; **go to coordinates**; a voice test.
- **English, Dutch, French and German.** Your position comes from GeoClue and stays on the phone.
- **The Ctrl Tonal look**: every screen in tones of one colour, MapsCtrl's sky blue or, with **Colour
  from wallpaper** (on by default), the phone's accent colour; light, dark and pure black themes; cards
  as solid rounded blocks, a floating pill tab bar that blurs the map and lists under it, and **Reduce transparency** for a solid tab bar.
- **Easter egg:** zoom the map all the way out and the world says hello.

Not possible on Phosh: hiding the app in screenshots and in the app switcher (apps can't ask for that
there; the settings are still kept in backups), Android's text-to-speech settings (MapsCtrl shows which
speech engine it uses instead), Android's location permission screen (GeoClue asks through Phosh;
Settings can ask again). "Colour from wallpaper" uses the accent colour picked in
the phone's settings, as Phosh has no wallpaper colours. Moving the 0.2.0 Android maps (`.mwm`) has no meaning here.

## Build

```sh
scripts/make-sysroot.sh                            # once: the phone's libraries (Alpine aarch64)
scripts/build-phone.sh --release                   # cross-build for the phone
PHONE=user@172.16.42.1 scripts/install-phone.sh    # build and install into the phone's ~/.local
scripts/make-release.sh                            # the release tarball
python3 -I scripts/i18n.py table . <android-res>   # translation tables from the Android strings
python3 -I scripts/icons.py                        # the symbolic icons from data/icons/src
python3 -I scripts/make-icon.py <android-res>/ data/icons/com.vknxworks.MapsCtrl.png night   # the app icon
```

`crates/mapsforge` (Mapsforge map reader and vector tile encoder) and `crates/brouter` (BRouter port)
build and test on their own with `cargo test`.

For testing on a phone without touching a running MapsCtrl or its data: `MAPSCTRL_TEST=1` (its own app
id and keyring items) with `XDG_DATA_HOME`/`XDG_CONFIG_HOME`/`XDG_CACHE_HOME` pointing at a test folder;
`MAPSCTRL_FAKE_FIX=lat,lon` for a position, `MAPSCTRL_TAB`/`MAPSCTRL_PAGE` to open a screen.
`MAPSCTRL_TEST_FRAMES=12` scrolls the visible tab page for 4 s after 12 s and prints the frame times
(`CTRL_BLUR=0` turns the tab bar's blur off, `CTRL_BLUR_RADIUS=20` sets its radius).
`MAPSCTRL_BENCH=lat,lon mapsctrl` times making and drawing whole screens of map tiles there from the
downloaded maps (no window; `MAPSCTRL_BENCH_SCALE=3` for the phone's display scale).

## Licence and credits

GPL-3.0-only, like MapsCtrl. Map data © OpenStreetMap contributors (ODbL), maps and search data from
download.mapsforge.org, routing data from brouter.de, terrain data from Terrain Tiles (Mapzen/Tilezen,
AWS Open Data), public transport from Transitous. BRouter is MIT licensed (the profiles in
`data/brouter` come from BRouter; `moped.brf` is MapsCtrl's own).
