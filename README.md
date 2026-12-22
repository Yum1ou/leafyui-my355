# LeafyUI for Miyoo Flip

A launcher for the Miyoo Flip that runs PortMaster games natively on the stock
firmware and has a music player built in. Material 3 Expressive look, written in
Rust, one static binary.

| | | |
|---|---|---|
| ![Home](screenshots/home.png) | ![Carousel](screenshots/carousel.png) | ![Quick settings](screenshots/quick-settings.png) |
| ![Music](screenshots/music.png) | ![Player](screenshots/player.png) | ![Lyrics](screenshots/lyrics.png) |

## What's in it

- **Games**: drop PortMaster `.zip` files into the `Games` folder and they install on the next boot. No emulation layer, ports run on the device's own GPU.
- **Music**: FLAC, MP3, M4A, OGG, WAV. Word-by-word lyrics from `.lrc` files. Bit-perfect output to a USB DAC. Keeps playing with the lid closed, and L1/R1 still skip tracks.
- **Looks**: colors taken from your wallpaper, or one of 25 themes (Catppuccin, Nord, Rosé Pine…), or your own theme as a small text file in `Themes`. Five home layouts, adjustable corners, glass, animated wallpapers.
- Wi-Fi, Bluetooth (experimental), an in-game menu, 9 languages.

## Install

1. Back up your SD card first.
2. Build the binary (below) and put it at `sdcard/.leafyui/bin/leafyui`.
3. Copy everything in `sdcard/` to the root of the card, next to the stock firmware files.

The firmware itself isn't touched, only the card. Ports also need a compatibility
layer in `.leafyui/compat/` (glibc, a 32-bit rootfs, the Mali GBM driver). It's
the same one spruce/PyUI use, and it's too big for this repo.

## Build

```sh
cargo install cargo-zigbuild
cargo zigbuild --release --target aarch64-unknown-linux-musl
```

You need [Zig](https://ziglang.org) on your `PATH`. On a PC it runs without a
window from a key script and saves screenshots to `/tmp/leafyui-host/shots`:

```sh
cargo run -- ui --root some/folder --sim "wait:300 shot:home menu wait:500 shot:quick"
```

## Credits

Designed by Yumiou, coded by Claude.
Google Sans Flex and Material Symbols fonts (OFL / Apache 2.0, licenses in
`sdcard/.leafyui/res/fonts`). Wallpapers from GNOME (CC-BY-SA 3.0). UI sounds
from AOSP (Apache 2.0).
