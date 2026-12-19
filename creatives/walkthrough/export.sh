#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
temp=$(mktemp -d .render.XXXXXXXX)
trap 'rm -rf "$temp"' EXIT
node audio.cjs "$temp/mix.f32"

# Start on bar 17 and slow 126 BPM to 120 while preserving pitch.
node render.cjs | ffmpeg -v error -f rawvideo -pixel_format rgba \
  -video_size 1920x1080 -framerate 30 -i - \
  -f f32le -ar 48000 -ac 2 -i "$temp/mix.f32" \
  -i assets/breath-excerpt.mp3 \
  -filter_complex "[2:a]atrim=start=0.46,asetpts=PTS-STARTPTS,atempo=0.952381,aresample=48000,atrim=duration=48,afade=in:d=0.08,afade=out:st=44.25:d=3.7,volume=-8.5dB[score];[1:a][score]amix=inputs=2:duration=first:normalize=0[out]" \
  -map 0:v -map '[out]' \
  -metadata "comment=Breath by KV | https://www.youtube.com/c/KVmusicprod | Royalty Free Music by https://www.free-stock-music.com/kv-breath.html | CC BY 4.0 https://creativecommons.org/licenses/by/4.0/ | Edited for length, tempo and mix." \
  -c:a aac -b:a 192k \
  -vf 'scale=out_color_matrix=bt709,format=yuv420p' \
  -colorspace bt709 -color_primaries bt709 -color_trc bt709 \
  -c:v libx264 -preset fast -crf 15 -movflags +faststart "$temp/Bear.mp4"
node verify.cjs "$temp/Bear.mp4"
mv "$temp/Bear.mp4" Bear.mp4
