#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"

# Keep the previous video intact if rendering or verification fails.
temp=$(mktemp -d .render.XXXXXXXX)
trap 'rm -rf "$temp"' EXIT
node render.cjs | ffmpeg -v error -f rawvideo -pixel_format rgba \
  -video_size 1920x1080 -framerate 30 -i - -an \
  -vf 'scale=out_color_matrix=bt709,format=yuv420p' \
  -colorspace bt709 -color_primaries bt709 -color_trc bt709 \
  -c:v libx264 -preset fast -crf 15 -movflags +faststart "$temp/Bear.mp4"
node verify.cjs "$temp/Bear.mp4"
mv "$temp/Bear.mp4" Bear.mp4
