# Changelog

What changed in each release of MapsCtrl for Linux, newest first. Every release on the [Releases page](https://github.com/VoidedKN0X/MapsCtrl-Linux/releases) has the same notes, with the download and its SHA-256.

This file follows the release list in the app's AppStream metadata (`data/com.vknxworks.MapsCtrl.metainfo.xml`), which is what GNOME Software shows.

## v1.0.36 (2027-01-02)

**Fixed**

- With the phone on its side and the keyboard open there is only a low strip left for the app. The field you type in now stays in sight there in more cases, also with very large text
- Time of a journey by public transport: a number that can't be is now marked, and the app says what it can be. Before, the old number was kept without a word
- A finger that goes up or down over a number field scrolls the page and leaves the number alone. A tap on the field opens the on-screen keyboard
- When a server sends the app on to another server, that one is no longer told the address the app came from
- GPX files: read with a newer library
- A newer library for the connection with the phone's keyring, where the app keeps its keys

Tested on a PC with the phone's system and the map of Liechtenstein: a place found and saved, a route, the directions on the way, right and wrong times; 400 starts with and without a PIN. On a Fairphone 6: the update from 1.0.35 with a PIN, a wrong and the right PIN, five starts while locked. Not tried: a real drive.

## v1.0.35 (2027-01-01)

**The start and the end of a route are shown whole.** A longer name, such as "Ma position" in French with larger text, goes on to a second line instead of being cut off.

**Typing a time for public transport.** A text that is no time leaves the time as it was; before, it became 0.

**Settings saved for the first time are always kept.** Rarely, a file that was read at the very moment it was first saved counted as unreadable until the next start. That was found in a test, never seen in the app.

Seen on a PC with the phone's system: 11 pages in German and French on a screen of 360 points, also with larger text; starting with the app lock's file cut short, missing and damaged: MapsCtrl stayed locked; 400 starts, half of them on one processor core and half of them with the app lock on. On a Fairphone 6: the update from the version before with a PIN, a wrong and the right PIN, and five locked starts. Not seen on the phone itself: the route page.

## v1.0.34 (2026-12-31)

**Fixed: the button for route options read oddly.** With something to avoid turned on, it said "Avoiding Avoid toll roads, Avoid motorways" and was cut off. It now says "Avoiding toll roads, motorways" and takes a second line when it needs one.

**Fixed: a rare crash.** MapsCtrl could, rarely, close by itself while a window to save a file closed.

Seen on a PC with the phone's system and a made-up position: the route options turned on and off, one, two and three at a time, also in German and French with large text on a screen of 360 points; a saved place renamed and deleted; a settings file saved, cancelled and replaced; every page in German and French on a screen of 360 points; at rest at most 10 ms of processor time in 30 seconds. On a Fairphone 6: the update from 1.0.33 with a PIN, a wrong and the right PIN, and three fresh starts. Not tried: a real route with these options in this version, and the window to save a file on the phone itself. The crash was too rare to show that it is gone in the app itself.

## v1.0.33 (2026-12-30)

"Forgot PIN?" now deletes only once your phone's keyring is open. The keyring can ask for its password first, and that question can stay up for two minutes; before, your saved places and tracks were already deleted while it waited (found by reading). Close the question, leave it unanswered or answer the phone's own question with no, and nothing is touched: the page says the lock is still on. On a narrow window with larger text, the map's credit, the tile for routing data and the line on your profile page show their whole text. Checked on a Fairphone 6 with made-up data and a test build of the same code: updated from 1.0.32 with a PIN, a wrong PIN refused, the right one opens, five locked starts in a row, and "Forgot PIN?" to its end. On a PC with the phone's system: every file compared before and after for each of those answers, and every page in German and French on a window 360 px wide.

## v1.0.32 (2026-12-30)

With large text, the grey hint in an empty field stays whole: its letters get smaller or its text is shorter; before, its end was cut off. On the map, the words in the search field and the credit below stay whole too, and so do the title of a page and the name of the open tab. Sizes under 1000 bytes are written in your language. Checked on a Fairphone 6 with made-up data and a test build of the same code: updated from 1.0.31 with a PIN, PIN changed, after a restart the old one is refused and the new one opens, and the map and the downloads page opened. On a PC with the phone's system: every page in German and French at twice the text size, and 100 starts with and without a PIN. Not tried: turning the phone itself, a real finger.

## v1.0.31 (2026-12-30)

With the phone on its side, the page for your PIN goes back to its top after a wrong PIN, so you see "Wrong PIN" or how long to wait. Before, that text stayed out of sight when you had scrolled down to the lower digits. When the phone asks for the keyring's password while the app is locked, you can type your PIN meanwhile: the page says that it waits and opens by itself once you've answered. While the keyring hasn't answered, your saved places wait and come by themselves; "Start empty" is no longer offered then. "Try again" asks the keyring again. A place sent to MapsCtrl by another app as coordinates (a "geo:" link) opens on the map; before, MapsCtrl only came to the front. With the phone on its side, the map's buttons stand in a row, and with very large text the travel modes go on in a second row. The turning circle that shows MapsCtrl is busy is visible again. **Changed:** The text about downloads says when they are fetched: only when you start one. Checked on a Fairphone 6 with made-up data and a test build of the same code: updated from 1.0.30 with a PIN, a wrong PIN refused, PIN changed, after a restart the old one is refused and the new one opens. On a PC with the phone's system: the lock page on its side at two text sizes with wrong PINs, the wait and the right PIN, a keyring that answers late, the map on its side, the travel modes in very large text, the circle, the PIN typed while the keyring's question is up, a place saved while that question is up, a place opened from another app meanwhile. Not tried: turning the phone itself, a real finger.

## v1.0.30 (2026-12-30)

**Fixed:** a button on the navigation page works when you hold it a little longer. Before, a press on "End" or "Mute voice" was lost when a new position came in before you let go. Buttons pressed with a keyboard or a screen reader could be lost the same way. Scrolling these panels isn't interrupted by new positions any more either.

**Fixed:** with the phone on its side the upper and the lower panel stand beside each other. Before, the lower one covered the travel modes and the route options while you planned a route, and at a large text size the distance to the next turn while navigating.

**Better:** at a large text size the time of a route, the arrival, the time and distance left and the distance to the next turn are shown whole. Your own position on the map stays free of the panels; when you follow a track, scroll the panel for the other figures.

**Better:** at a large text size the card of a place fits the screen, with its close and copy buttons, and long titles go on to a second line.

**Better:** the lock page stays still while you type your PIN with a keyboard, and "Wrong PIN" stays in sight. When you close the question for the phone's password after "Forgot PIN?", MapsCtrl says that nothing was deleted.

Checked on a PC with the phone's system, a made-up position and an offline map: planning, navigating and following a track, upright and on its side at normal and twice the text size, with a stand-in for a finger: buttons held up to 2.5 seconds, 20 quick taps and scrolling while a position came in every second, arriving with a finger down, and 100 starts with and without an app PIN. On a Fairphone 6: updated over 1.0.29 with an app PIN, a wrong PIN refused, following a track with large text and "End" held for 1.5 seconds with a stand-in for a mouse, voice off. Not tried: a real finger on the screen, a real ride, and turning the phone itself.

## v1.0.29 (2026-12-29)

Moving the map no longer counts as a tap: the card of a place you opened stays open, and no other place opens when you let go. Holding on the map leaves a pin with its card; after letting go with a finger it used to disappear. The card also scrolls when you start on one of its texts. Tested with a real touch on a PC with the phone's system, with the map of Liechtenstein, at normal and double text size; on a Fairphone 6 moving the map with an open card, the pin after holding, and the update from 1.0.28 with PIN unlock and a restart were checked, with a mouse pointer instead of a finger.

## v1.0.28 (2026-12-29)

**Fixed:** MapsCtrl could close by itself when it was opened in a very low window, as on a phone on its side with the keyboard open. Short messages such as "Saved" stay on one line.

**Better:** Typing with the phone on its side: when the keyboard leaves only a low strip of the window, the search keeps its field and the cursor in sight; the tab bar, the scale and the credit line of the map step aside meanwhile. On the first start, the note about maps leaves the search and your profile free.

Found by testing on a PC with the phone's system, "Saved" on a Fairphone 6. Checked on the PC: typing in windows as low as the keyboard leaves, at normal and twice the text size, all pages upright and sideways, and 100 starts in a row. Checked on a Fairphone 6 with made-up maps: the update from 1.0.27 with an app PIN and a stand-in for the fingerprint reader, a wrong PIN, and changing the PIN. Not tried: a real finger, and turning the phone itself.

## v1.0.27 (2026-12-28)

**Better:** The PIN of the app lock is kept more carefully. When the phone's storage is full or its keyring doesn't take a new PIN, MapsCtrl says so and your old PIN keeps working. Your PIN, saved places and tracks also stay when the phone's keyring service, gnome-keyring, is replaced by its successor oo7. A rare case in which the app wouldn't have opened is gone; it was found by reading the code and never seen in MapsCtrl.

Held sideways, the credit line of the map no longer runs under the buttons. With large text, long answers and the number and size of your maps are shown whole.

Found by testing on a PC with the phone's system, and checked there: a full storage, the change of keyring service with a saved place and a track, "Forgot PIN?", 100 starts in a row, and all pages at twice the text size, upright and sideways. Checked on a Fairphone 6 with made-up maps: the update from 1.0.26 with an app PIN and a stand-in for the fingerprint reader, a wrong PIN, and changing the PIN. Not tried: a real finger.

## v1.0.26 (2026-12-27)

Leaving Settings while MapsCtrl asked for your finger could still turn fingerprint unlock on. The question now ends when you leave the page. (Seen on a Fairphone 6 with a stand-in fingerprint reader; not tried with a real finger.)

## v1.0.25 (2026-12-27)

**Better:** - Pages no longer run off the screen with very large text in German and French, buttons show their whole text, and longer descriptions aren't cut off after a few lines. On the page with the licences each licence stands under its description there.
- The dots of a long PIN stay on the screen.
- A screen reader reads the delete key of the PIN pad by its name.
- The corners of a long message no longer cut into its words.
- When your saved places can't be read, importing a GPX file says so and changes nothing. (Found by reading the code.)
- Settings and GPX files you save are written whole: when that fails, the file from before stays. (Found by reading the code.)

Security: stricter checks when you change the PIN, turn on the fingerprint or turn off the app lock.

Tried on a Fairphone 6 with a made-up map and a stand-in fingerprint reader, with the update from 1.0.24; the PIN and the settings stay. French, and the names for a screen reader, on a PC with the phone's system. Not tried with a real finger.

## v1.0.24 (2026-12-26)

The compass no longer stays on behind the lock, behind another app, or after you moved the map by hand or tapped "Turn north up". Letting go of it doesn't hold the window up either when the sensor service is slow. All three were found by reading the code; tried on a phone with a made-up position, not with the real sensor.

A setting that can't be saved is said, once.

The page that asks for your PIN in Settings has a back button now, and leaving it while the PIN is being checked turns nothing on or off afterwards.

Turning on "Unlock with fingerprint" asks for your PIN first now, so that nobody else can add a finger as a way in. Read in the code and tried with a stand-in reader; a real finger was not tried.

The "App lock" switch in Settings shows the real state again after you leave the PIN page without a PIN.

## v1.0.23 (2026-12-25)

Places and tracks saved while this phone's keyring doesn't answer are an ordinary file until the keyring answers; they are now encrypted as soon as it does, instead of at the next change or start. When the phone's speech program hangs, MapsCtrl ends it after 20 seconds and goes on with the next directions; before, it waited without end. An arrival message that the server redirects elsewhere no longer counts as sent, and it is never sent on to another server. The sound for driving too fast reaches the phone's feedback service, which refused it before. The keys of the PIN page stay in place while its text changes; at large text, taps could miss. New: short vibrations on tabs, switches and PIN keys, and a firmer one for a wrong PIN, in the same places as on Android. They follow the phone's own feedback setting. Tested with a stand-in for the speech program and a made-up route; fingerprint not tried.

## v1.0.22 (2026-12-25)

A damaged file on this phone (settings, saved places and tracks, or the list of maps) no longer makes MapsCtrl start over without a word: what can still be read stays, the damaged file is kept as a copy, and you are told once. When a place can't be saved, for example because the phone's storage is full, MapsCtrl now says so instead of "Saved". During navigation the notification is only sent again when its text changes. **Security:** when the app lock's own file is damaged or gone, MapsCtrl stays locked with your PIN, or waits for the phone's keyring.

## v1.0.21 (2026-12-25)

The map kept asking for your position while it was covered by another app or by the lock. It now only does so while the map is in front of you. Navigation and recording a track go on as before. Nothing was saved or shown. Tried with a made-up position.

## v1.0.20 (2026-12-25)

Security: while MapsCtrl is locked, open menus and windows are hidden too. They come back when you unlock it, with what you typed, and you stay on the page you were on.

## v1.0.19 (2026-12-24)

With "Lock again: As soon as you leave", opening the menu of a text field no longer locks the app; leaving still does. The quick search buttons (Food, Fuel and so on) work again after you typed something: before, the list kept loading. When the phone's keyring doesn't answer, the lock no longer calls that a wrong PIN. The links to the source code and for reporting a bug lead to MapsCtrl for Linux.

## v1.0.18 (2026-12-24)

Panels that slide up from the bottom now grow with what is in them: search results in Choose start and Add a stop no longer stay hidden below the edge.

## v1.0.17 (2026-12-23)

While MapsCtrl is locked, its PIN page no longer wakes the phone twice a second.

## v1.0.16 (2026-12-23)

"Forgot PIN?" also deletes a saved-places file that MapsCtrl had set aside because it couldn't be read. Downloaded maps stay.

## v1.0.15 (2026-12-23)

"Forgot PIN?" now asks twice, deletes your places, tracks and recent searches first and takes the lock off last. If the app is stopped halfway, the reset is finished at the next start, before anything is shown. With large text, the route's start and end, the ways to travel and the buttons under a place are no longer cut off in Dutch, French and German.

## v1.0.14 (2026-12-22)

Messages about downloads, routes and the network say what is wrong in plain words and in your language, without technical codes.

## v1.0.13 (2026-12-22)

Maintenance: the app now reaches the phone's keyring in one way only, which makes it a little smaller. Route planning, turn-by-turn navigation and re-routing were re-checked with this version.

## v1.0.12 (2026-12-22)

Tapping the tab you are already on (Saved, Downloads, More) now really scrolls its page back to the top; it did nothing before.

## v1.0.11 (2026-12-22)

Spoken directions are now optional: MapsCtrl no longer installs the 18 MB espeak-ng voice by itself. If you use voice guidance and it is missing, Settings > Voice and language tells you how to add it (sudo apk add espeak-ng); everything else works without it. Long messages wrap instead of being cut off, and tapping the open tab goes back to the top.

## v1.0.10 (2026-12-18)

The app lock is harder to get around: it stays on when its settings file is removed, the wait after wrong PINs survives a restart, the app locks when the phone's screen locks, and Forgot PIN asks for the phone's password first. Messages appear above the tab bar. In French, Dutch and German the Import/Export and Add maps buttons show their whole text now.

## v1.0.9 (2026-12-16)

Final review on a real phone: layout and text fixes (labels no longer cut off, in all four languages), lower idle CPU use where found, and screenshots for GNOME Software. Details in the commits.

## v1.0.8 (2026-12-15)

The floating tab bar sits lower: 12 px above the bottom edge instead of higher up, with lists, mini player, buttons and toasts moved along.

## v1.0.7 (2026-12-15)

Full review: memory leaks fixed, lower idle battery use, smoother scrolling with the Android blur, text grows with the system text size, no keyboard popping up on page open, a "Run in the background" switch where the app can run in the background, translations and dates in your language, and many smaller look and stability fixes.

## v1.0.6 (2026-12-14)

Screens line up with the Android app: content and top bars 20 px from both edges, no doubled top bar padding.

## v1.0.5 (2026-12-14)

The Ctrl Tonal look of the Android app: colours from one tone (colour from the system accent by default), floating tab bar, new cards, switches and top bars, new app icon, system fonts. Tab headers with the MapsCtrl wordmark, new navigation card. Map speed from 1.0.4 unchanged.

## v1.0.4 (2026-12-14)

The map loads about 10x faster: from launch to a fully drawn map 0.8 s instead of 2.4 s at street level and 1.75 s instead of 13.5 s zoomed out; zooming and panning about 10x faster. A faster memory allocator, leaner tiles, a shared tile worker pool with caching, and no redraw at start-up.

## v1.0.3 (2026-12-14)

The map download source line in Add maps is now aligned with the rows below it.

## v1.0.2 (2026-12-13)

The app could make two encryption keys at once and lose data sealed with the first; background checks could hang the first time they needed the keyring.

## v1.0.1 (2026-12-13)

Background checks could hang the first time they needed the keyring.

## v1.0.0 (2026-12-13)

First release.
