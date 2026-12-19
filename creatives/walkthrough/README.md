# Bear walkthrough

[Watch Bear.mp4](Bear.mp4) · 48 seconds · 1920 × 1080 · 30 fps · H.264 with stereo AAC

The walkthrough animates Bear’s demo screenshot with simulated clicks, typing, and UI state changes. It runs independently of the desktop app and needs no screen recording permission.

## Rebuild

Use Bash, Node.js 22 with npm, and FFmpeg with libx264 and AAC, plus ffprobe on your PATH. The reference export used Apple Silicon macOS, Node 22.22.2 (see `.nvmrc`), npm 10.9.7, and FFmpeg 9.1. The terminal and diff use the macOS Menlo font. Other fonts or encoder versions can change the output.

From the repository root, run

```sh
cd creatives/walkthrough
npm ci
npm run build
```

The build mixes a local excerpt of “Breath” by KV with synthesized interaction sounds. It needs no music download or narration. It streams frames from `render.cjs` to FFmpeg using `export.sh`. It checks the new video before replacing `Bear.mp4`, then generates `Bear.html`. Open that file in a browser to use the chapter buttons offline. It embeds the video, so Git ignores this duplicate.

## Edit and preview

- Edit `chapters.json` to change the chapter labels and notes shared by the video and player. Each row holds the start time in video seconds, the title, and the note.
- Edit `render.cjs` for animation timing, UI content, and the opening and closing titles. The animation clock uses the start of Conversation status as zero. Subtract 14 from a video timestamp to find its animation time. Moving a chapter label alone leaves the animation in place.
- The model label comes from `modelPicker()`. The first entries in `camera` and `mouse` set their initial positions. Later entries give start time, duration, x, y, and (for the camera) zoom. Positions use the 1440 × 952 logical window. `clicks.json` sets both pointer pulses and click sounds in video seconds.
- Edit `audio.cjs` to change the typing and zoom sounds. Audio cues use video seconds throughout. The seeded synthesizer writes 48 kHz stereo float samples to a temporary file. Adjust the final gain in `export.sh`.
- `assets/` freezes the Bear wordmark, Nunito Sans fonts and license, and a copy of `docs/images/bear-desktop.png` as `demo.png`. Keep the 2× screenshot dimensions and check the crop coordinates if you replace it.

Preview selected video seconds without encoding the full film. This writes `sheet.png`. Omit the timestamps for a default set of frames.

```sh
npm run preview -- 1 15 23 47
```

## Verify

- `npm test` uses ffprobe to check the MP4 format, duration, frame count, stereo audio format and duration, and chapter timing.
- `npm run player` regenerates the standalone player from the existing MP4 and chapter file.
- `npm run test:player` regenerates the player and checks every chapter jump in headless Google Chrome. This optional check requires Chrome installed locally.

## Music credit for publication

Include this credit in the description when publishing the video.

```text
Breath by KV | https://www.youtube.com/c/KVmusicprod
Royalty Free Music by https://www.free-stock-music.com
Creative Commons / Attribution 4.0 International (CC BY 4.0)
https://creativecommons.org/licenses/by/4.0/
Edited for length and tempo, faded and mixed with interaction sounds.
```

The [original track](https://www.free-stock-music.com/kv-breath.html) is licensed separately from the code. `assets/breath-excerpt.mp3` contains 47 seconds starting at 0:30. The build adjusts 126 BPM to 120 BPM and fades the music over the logo.
