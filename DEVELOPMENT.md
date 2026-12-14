# MapsCtrl for Linux phones: development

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
`MAPSCTRL_TEST_PAN=12` pans the map for 4 s after 12 s and prints the frame times (the map under the blurred tab bar).
`MAPSCTRL_BENCH=lat,lon mapsctrl` times making and drawing whole screens of map tiles there from the
downloaded maps (no window; `MAPSCTRL_BENCH_SCALE=3` for the phone's display scale).

## Test builds

Everything above that reads `MAPSCTRL_…` or `CTRL_BLUR…` variables (test instances, opening
screens, the frame test, filling in forms) only exists in builds with the `testhooks` cargo feature, which
is off by default and never used by `scripts/make-release.sh`:

```sh
scripts/build-phone.sh --release --features testhooks
cargo test --features testhooks
```

Release builds contain none of it (`strings mapsctrl | grep -i MAPSCTRL_` finds nothing).
