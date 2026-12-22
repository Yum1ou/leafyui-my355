#!/bin/sh
# AOSP UI sound effects (frameworks/base/data/sounds/effects, Apache 2.0) -> WAV for tinyplay/aplay
set -e
cd "$(dirname "$0")/.."
SRC=assets/sounds_dl
OUT=sdcard/.leafyui/res/sounds
mkdir -p "$OUT"
conv() { ffmpeg -loglevel error -y -i "$SRC/$1.ogg" -af "volume=-5dB" -ar 48000 -ac 2 -c:a pcm_s16le "$OUT/$2.wav"; }
conv Effect_Tick_48k nav
conv KeypressStandard_48k select
conv KeypressDelete_48k back
conv KeypressReturn_48k confirm
conv Trusted_48k launch
conv KeypressInvalid_48k error
conv ChargingStarted_48k charge
conv LowBattery lowbat
conv Lock_48k lock
conv Unlock_48k unlock
echo "UI sounds: Android Open Source Project, frameworks/base/data/sounds/effects (Apache License 2.0)" > "$OUT/CREDITS.txt"
