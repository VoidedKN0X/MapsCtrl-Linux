# MapsCtrl for Linux phones

[![Tests](https://github.com/VoidedKN0X/MapsCtrl-Linux/actions/workflows/ci.yml/badge.svg?branch=main&event=push)](https://github.com/VoidedKN0X/MapsCtrl-Linux/actions/workflows/ci.yml) [![Latest release](https://img.shields.io/github/v/release/VoidedKN0X/MapsCtrl-Linux?label=release)](https://github.com/VoidedKN0X/MapsCtrl-Linux/releases/latest) [![License: GPL-3.0](https://img.shields.io/badge/license-GPL--3.0-blue)](LICENSE)

A native GTK4/libadwaita version of [MapsCtrl](https://github.com/VoidedKN0X/MapsCtrl), the private,
offline maps and navigation app, for Linux phones (postmarketOS/Alpine, Phosh). Written in Rust, with
the Android app's Ctrl Tonal look. No Android runtime, no emulation.

MapsCtrl shows OpenStreetMap maps you download once, then works without a connection: search on the
phone, routes by car, moped, bike and on foot worked out on the phone, and turn-by-turn navigation with
spoken directions. It only goes online when you start a download, ask for a public transport
route or share your ETA.

## Screenshots

<p><img src="data/screenshots/1-map.png" width="200" alt="Offline maps with your saved track"> <img src="data/screenshots/2-search.png" width="200" alt="Offline search"> <img src="data/screenshots/3-saved.png" width="200" alt="Saved places and tracks"></p>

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
  PIN?" that asks for the phone's own password first (deletes saved places, tracks and recent searches).
- **Back up and restore settings** to a JSON file, showing what changes first, never weakening privacy.
- **Opens `geo:` links** from other apps; **go to coordinates**; a voice test.
- **English, Dutch, French and German.** Your position comes from GeoClue and stays on the phone.
- **The Ctrl Tonal look**: every screen in tones of one colour, MapsCtrl's sky blue or, with **Colour
  from wallpaper** (on by default), the phone's accent colour; light, dark and pure black themes; cards
  as solid rounded blocks, a floating pill tab bar that blurs the map and lists under it, and **Reduce transparency** for a solid tab bar.
- **Short vibrations** when you switch tabs, flip a switch or type your PIN; a firmer one after a wrong PIN. They follow the
  phone's own feedback setting (feedbackd): on silent nothing vibrates. The app has no switch of its own for them.
- **Easter egg:** zoom the map all the way out and the world says hello.

Not possible on Phosh: hiding the app in screenshots and in the app switcher (apps can't ask for that
there; the settings are still kept in backups), Android's text-to-speech settings (MapsCtrl shows which
speech engine it uses instead), Android's location permission screen (GeoClue asks through Phosh;
Settings can ask again). "Colour from wallpaper" uses the accent colour picked in
the phone's settings, as Phosh has no wallpaper colours. Moving the 0.2.0 Android maps (`.mwm`) has no meaning here.

## Install on your phone (postmarketOS / Alpine, aarch64)

**With apk (recommended).** Add the [Ctrl apk repository](https://github.com/VoidedKN0X/ctrl-apk) to the phone once (three commands, in its README), then:

```sh
sudo apk add mapsctrl
```

It installs in `/usr` with everything it needs, and updates with the rest of the system (`sudo apk upgrade`, or GNOME Software's updates).

**Or by hand, from a release:**

Download `MapsCtrl-Linux-<version>-aarch64-alpine.tar.gz` from the
[latest release](https://github.com/VoidedKN0X/MapsCtrl-Linux/releases/latest), then on the phone:

```sh
sudo apk add gtk4.0 libadwaita libshumate sqlite-libs gnome-keyring geoclue
tar xzf MapsCtrl-Linux-*-aarch64-alpine.tar.gz && cd MapsCtrl-Linux-*-aarch64-alpine
sh install.sh
```

Spoken directions are optional and need a voice program: `sudo apk add espeak-ng` (18 MB; English, Dutch,
French and German). Without it MapsCtrl uses Speech Dispatcher (`spd-say`) when installed, or Flite
(English only); with none of them everything else works and *Settings > Voice and language* says how to
add one.

## Built by GitHub

**Built by GitHub, not on a personal computer.** Releases are built by [GitHub Actions](.github/workflows/ci.yml)
from the code in this repository, natively on aarch64 in Alpine edge, after the tests pass; the job that
builds has no secrets and the job that publishes runs none of the app's code.

**Check a download.** Compare `sha256sum MapsCtrl-Linux-<version>-aarch64-alpine.tar.gz` with the SHA-256 in
the release notes, and check where it was built with the [GitHub CLI](https://cli.github.com/):
`gh attestation verify MapsCtrl-Linux-<version>-aarch64-alpine.tar.gz -R VoidedKN0X/MapsCtrl-Linux --signer-workflow VoidedKN0X/ctrl-apk/.github/workflows/app-release.yml`
(the release workflow is shared by all Ctrl apps and lives in the Ctrl apk repository).

## Privacy

MapsCtrl has no server of its own and no analytics. It only talks to:

- **download.mapsforge.org**, for the list of maps and the maps and search data you download
- **brouter.de**, for the routing data you download
- **elevation-tiles-prod.s3.amazonaws.com**, for the terrain data you download
- **Transitous** (api.transitous.org), only when you pick Transit: your start, destination and time
- **your ntfy server**, only with **Share my ETA** on: your destination's name, arrival time and
  distance left, never your position

Search, navigation and car, moped, bike and foot routes are worked out on the phone. The links on the
You page and the links you tap open in your browser.

## Security

Found a security problem? Please don't open a public issue: [report it privately](https://github.com/VoidedKN0X/MapsCtrl-Linux/security/advisories/new). [SECURITY.md](SECURITY.md) says what counts, which versions get fixes and how releases are built and protected.

## Build

Building from source, the tests and the test hooks: see [DEVELOPMENT.md](DEVELOPMENT.md).

## Support the project

MapsCtrl is free and open source. If it's useful to you, you can support development on [GitHub Sponsors](https://github.com/sponsors/VoidedKN0X). Bugs and ideas are welcome in the [issue tracker](https://github.com/VoidedKN0X/MapsCtrl-Linux/issues). Starring the repo helps too.

## The Ctrl series

Native apps for self-hosted services and everyday tools, all with the same design. Most of them exist for Android and for Linux phones (postmarketOS / Phosh). The Android apps install from their Releases page or the [CtrlF-Droid](https://github.com/VoidedKN0X/CtrlF-Droid) F-Droid repo, the Linux apps with apk from the [Ctrl apk repository](https://github.com/VoidedKN0X/ctrl-apk).

| App | What it's for | Android | Linux |
| --- | --- | --- | --- |
| AdCtrl | Control your AdGuard Home DNS server | [AdCtrl](https://github.com/VoidedKN0X/AdCtrl) | [AdCtrl-Linux](https://github.com/VoidedKN0X/AdCtrl-Linux) |
| ArrCtrl | Radarr, Sonarr, Prowlarr, Bazarr, qBittorrent, autobrr and Cleanuparr in one app | [ArrCtrl](https://github.com/VoidedKN0X/ArrCtrl) | [ArrCtrl-Linux](https://github.com/VoidedKN0X/ArrCtrl-Linux) |
| AskCtrl | Chat with Claude, OpenAI and your own AI servers, with your own keys | [AskCtrl](https://github.com/VoidedKN0X/AskCtrl) | [AskCtrl-Linux](https://github.com/VoidedKN0X/AskCtrl-Linux) |
| AuthCtrl | Offline two-factor authenticator with an encrypted vault | [AuthCtrl](https://github.com/VoidedKN0X/AuthCtrl) | [AuthCtrl-Linux](https://github.com/VoidedKN0X/AuthCtrl-Linux) |
| BeamCtrl | TV remote for phones with an IR blaster | [BeamCtrl](https://github.com/VoidedKN0X/BeamCtrl) | – |
| BinCtrl | Waste collection calendar for Belgium, with reminders | [BinCtrl](https://github.com/VoidedKN0X/BinCtrl) | [BinCtrl-Linux](https://github.com/VoidedKN0X/BinCtrl-Linux) |
| CallCtrl | Phone app: dialer, call history and in-call screen | [CallCtrl](https://github.com/VoidedKN0X/CallCtrl) | – |
| CameraCtrl | Private camera with RAW (DNG) on every lens | [CameraCtrl](https://github.com/VoidedKN0X/CameraCtrl) | [CameraCtrl-Linux](https://github.com/VoidedKN0X/CameraCtrl-Linux) |
| ChatCtrl | Matrix chat client for matrix.org and self-hosted Synapse | [ChatCtrl](https://github.com/VoidedKN0X/ChatCtrl) | [ChatCtrl-Linux](https://github.com/VoidedKN0X/ChatCtrl-Linux) |
| ClockCtrl | Alarms, timers, stopwatch and world clock | [ClockCtrl](https://github.com/VoidedKN0X/ClockCtrl) | [ClockCtrl-Linux](https://github.com/VoidedKN0X/ClockCtrl-Linux) |
| ContactCtrl | Contacts: browse, edit, import and export | [ContactCtrl](https://github.com/VoidedKN0X/ContactCtrl) | – |
| CordCtrl | Unofficial, native Discord client | [CordCtrl](https://github.com/VoidedKN0X/CordCtrl) | [CordCtrl-Linux](https://github.com/VoidedKN0X/CordCtrl-Linux) |
| CraftyCtrl | Manage Minecraft servers on Crafty Controller | [CraftyCtrl](https://github.com/VoidedKN0X/CraftyCtrl) | [CraftyCtrl-Linux](https://github.com/VoidedKN0X/CraftyCtrl-Linux) |
| DateCtrl | Calendar for the calendars on your phone and your accounts | [DateCtrl](https://github.com/VoidedKN0X/DateCtrl) | [DateCtrl-Linux](https://github.com/VoidedKN0X/DateCtrl-Linux) |
| DiagCtrl | Offline phone tests and reports | [DiagCtrl](https://github.com/VoidedKN0X/DiagCtrl) | – |
| DocCtrl | Private, offline viewer for PDFs, e-books and comics | [DocCtrl](https://github.com/VoidedKN0X/DocCtrl) | [DocCtrl-Linux](https://github.com/VoidedKN0X/DocCtrl-Linux) |
| FilesCtrl | File manager with NFS, SMB, SFTP, FTP and WebDAV | [FilesCtrl](https://github.com/VoidedKN0X/FilesCtrl) | [FilesCtrl-Linux](https://github.com/VoidedKN0X/FilesCtrl-Linux) |
| FluxCtrl | Native Fluxer chat client with voice and video calls | [FluxCtrl](https://github.com/VoidedKN0X/FluxCtrl) | [FluxCtrl-Linux](https://github.com/VoidedKN0X/FluxCtrl-Linux) |
| FrigateCtrl | Watch and review your Frigate NVR cameras | [FrigateCtrl](https://github.com/VoidedKN0X/FrigateCtrl) | [FrigateCtrl-Linux](https://github.com/VoidedKN0X/FrigateCtrl-Linux) |
| GalleryCtrl | Private, offline gallery with an encrypted vault | [GalleryCtrl](https://github.com/VoidedKN0X/GalleryCtrl) | [GalleryCtrl-Linux](https://github.com/VoidedKN0X/GalleryCtrl-Linux) |
| HomeCtrl | Native app for your Home Assistant | [HomeCtrl](https://github.com/VoidedKN0X/HomeCtrl) | [HomeCtrl-Linux](https://github.com/VoidedKN0X/HomeCtrl-Linux) |
| ImmichCtrl | Photos and backup for your Immich server | [ImmichCtrl](https://github.com/VoidedKN0X/ImmichCtrl) | [ImmichCtrl-Linux](https://github.com/VoidedKN0X/ImmichCtrl-Linux) |
| JellyCtrl | Movies, shows, music and Live TV from Jellyfin | [JellyCtrl](https://github.com/VoidedKN0X/JellyCtrl) | [JellyCtrl-Linux](https://github.com/VoidedKN0X/JellyCtrl-Linux) |
| LijnCtrl | Live De Lijn bus and tram departures | [LijnCtrl](https://github.com/VoidedKN0X/LijnCtrl) | [LijnCtrl-Linux](https://github.com/VoidedKN0X/LijnCtrl-Linux) |
| LinkCtrl | Connect your phone and computer (KDE Connect) | [LinkCtrl](https://github.com/VoidedKN0X/LinkCtrl) | [LinkCtrl-Linux](https://github.com/VoidedKN0X/LinkCtrl-Linux) |
| LumenCtrl | Private, offline photo and video editor | [LumenCtrl](https://github.com/VoidedKN0X/LumenCtrl) | [LumenCtrl-Linux](https://github.com/VoidedKN0X/LumenCtrl-Linux) |
| MailCtrl | Email for Gmail and Proton Mail | [MailCtrl](https://github.com/VoidedKN0X/MailCtrl) | [MailCtrl-Linux](https://github.com/VoidedKN0X/MailCtrl-Linux) |
| **MapsCtrl** (this app) | Private, offline maps and navigation | [MapsCtrl](https://github.com/VoidedKN0X/MapsCtrl) | [MapsCtrl-Linux](https://github.com/VoidedKN0X/MapsCtrl-Linux) |
| MemoCtrl | Notes on your Memos server | [MemoCtrl](https://github.com/VoidedKN0X/MemoCtrl) | [MemoCtrl-Linux](https://github.com/VoidedKN0X/MemoCtrl-Linux) |
| NaviCtrl | Music player for Navidrome servers | [NaviCtrl](https://github.com/VoidedKN0X/NaviCtrl) | [NaviCtrl-Linux](https://github.com/VoidedKN0X/NaviCtrl-Linux) |
| NtfyCtrl | Shared ntfy push service for the Ctrl apps, with topics and history | – | [NtfyCtrl-Linux](https://github.com/VoidedKN0X/NtfyCtrl-Linux) |
| PaperCtrl | Scan and browse documents on Paperless-ngx | [PaperCtrl](https://github.com/VoidedKN0X/PaperCtrl) | [PaperCtrl-Linux](https://github.com/VoidedKN0X/PaperCtrl-Linux) |
| PrintCtrl | Bambu Lab printers through Bambuddy, and Spoolman spools | [PrintCtrl](https://github.com/VoidedKN0X/PrintCtrl) | [PrintCtrl-Linux](https://github.com/VoidedKN0X/PrintCtrl-Linux) |
| ProxCtrl | Manage your Proxmox VE server | [ProxCtrl](https://github.com/VoidedKN0X/ProxCtrl) | [ProxCtrl-Linux](https://github.com/VoidedKN0X/ProxCtrl-Linux) |
| RecorderCtrl | Private, offline voice recorder | [RecorderCtrl](https://github.com/VoidedKN0X/RecorderCtrl) | [RecorderCtrl-Linux](https://github.com/VoidedKN0X/RecorderCtrl-Linux) |
| ReelCtrl | Video and music player for the files on your phone and network streams | [ReelCtrl](https://github.com/VoidedKN0X/ReelCtrl) | [ReelCtrl-Linux](https://github.com/VoidedKN0X/ReelCtrl-Linux) |
| RideCtrl | Offline maintenance, fuel and mod log for your vehicles | [RideCtrl](https://github.com/VoidedKN0X/RideCtrl) | [RideCtrl-Linux](https://github.com/VoidedKN0X/RideCtrl-Linux) |
| SeerrCtrl | Request movies and shows on Seerr / Jellyseerr | [SeerrCtrl](https://github.com/VoidedKN0X/SeerrCtrl) | [SeerrCtrl-Linux](https://github.com/VoidedKN0X/SeerrCtrl-Linux) |
| SendCtrl | Send files and text to nearby devices with LocalSend | [SendCtrl](https://github.com/VoidedKN0X/SendCtrl) | [SendCtrl-Linux](https://github.com/VoidedKN0X/SendCtrl-Linux) |
| ShutterCtrl | Remote control and photo transfer for Canon cameras | [ShutterCtrl](https://github.com/VoidedKN0X/ShutterCtrl) | – |
| SkyCtrl | Weather, air quality, pollen and warnings for your places | [SkyCtrl](https://github.com/VoidedKN0X/SkyCtrl) | [SkyCtrl-Linux](https://github.com/VoidedKN0X/SkyCtrl-Linux) |
| SoundCtrl | JBL headphones and speakers, without the account | [SoundCtrl](https://github.com/VoidedKN0X/SoundCtrl) | – |
| SumCtrl | Offline calculator, unit converter and work tools | [SumCtrl](https://github.com/VoidedKN0X/SumCtrl) | [SumCtrl-Linux](https://github.com/VoidedKN0X/SumCtrl-Linux) |
| SynapseCtrl | Administer your Matrix Synapse server | [SynapseCtrl](https://github.com/VoidedKN0X/SynapseCtrl) | [SynapseCtrl-Linux](https://github.com/VoidedKN0X/SynapseCtrl-Linux) |
| TalkCtrl | Cardo intercom settings, radio and updates | [TalkCtrl](https://github.com/VoidedKN0X/TalkCtrl) | – |
| TapoCtrl | Tapo plugs, bulbs and cameras on your home network | [TapoCtrl](https://github.com/VoidedKN0X/TapoCtrl) | [TapoCtrl-Linux](https://github.com/VoidedKN0X/TapoCtrl-Linux) |
| TextCtrl | Private SMS and MMS messaging | [TextCtrl](https://github.com/VoidedKN0X/TextCtrl) | – |
| TrueCtrl | Monitor and manage your TrueNAS server | [TrueCtrl](https://github.com/VoidedKN0X/TrueCtrl) | [TrueCtrl-Linux](https://github.com/VoidedKN0X/TrueCtrl-Linux) |
| TubeCtrl | YouTube without ads, with SponsorBlock, Return YouTube Dislike and DeArrow | [TubeCtrl](https://github.com/VoidedKN0X/TubeCtrl) | [TubeCtrl-Linux](https://github.com/VoidedKN0X/TubeCtrl-Linux) |
| VaultCtrl | Bitwarden and Vaultwarden password manager | [VaultCtrl](https://github.com/VoidedKN0X/VaultCtrl) | [VaultCtrl-Linux](https://github.com/VoidedKN0X/VaultCtrl-Linux) |
| WakeCtrl | Keep the screen awake, per app or while charging | [WakeCtrl](https://github.com/VoidedKN0X/WakeCtrl) | – |
| WrtCtrl | Manage your OpenWrt router | [WrtCtrl](https://github.com/VoidedKN0X/WrtCtrl) | [WrtCtrl-Linux](https://github.com/VoidedKN0X/WrtCtrl-Linux) |

## License and credits

GPL-3.0-only, like MapsCtrl. Map data © OpenStreetMap contributors (ODbL), maps and search data from
download.mapsforge.org, routing data from brouter.de, terrain data from Terrain Tiles (Mapzen/Tilezen,
AWS Open Data), public transport from Transitous. BRouter is MIT licensed (the profiles in
`data/brouter` come from BRouter; `moped.brf` is MapsCtrl's own).
