// Interaction sounds. All cue times use elapsed video seconds.
const fs = require('node:fs')
const rate = 48000
const mix = new Float32Array(48 * rate * 2)
const { sin, exp, PI } = Math
const tau = 2 * PI
let seed = 1491031709
function noise() {
  seed = (Math.imul(1664525, seed) + 1013904223) >>> 0
  return seed / 2147483648 - 1
}

// Equal-power stereo placement, with a short release on every voice.
function voice(start, length, volume, pan, wave) {
  const angle = ((pan + 1) * PI) / 4
  const left = Math.cos(angle) * volume,
    right = sin(angle) * volume
  const stop = Math.round(rate * length)
  for (let n = 0, i = 2 * Math.round(rate * start); n < stop && i < mix.length; n++, i += 2) {
    const sample = wave(n / rate) * Math.min(1, (stop - n) / 480)
    mix[i] += left * sample
    mix[i + 1] += right * sample
  }
}

// Mechanical clicks and quieter key presses, with seeded variations in tone.
function tap(at, level, pitch) {
  const pan = noise() * 0.18
  voice(
    at,
    0.085,
    level,
    pan,
    (t) =>
      (1 - exp(-3000 * t)) *
      (exp(-360 * t) * noise() +
        exp(-95 * t) * (0.6 * sin(tau * pitch * t) + 0.34 * sin(tau * pitch * 2.61 * t))),
  )
}
for (const at of require('./clicks.json')) {
  tap(at, 0.24, 1040 + 90 * noise())
  tap(at + 0.065, 0.081, 740)
}
for (const [start, end] of [
  [4.47, 5.06],
  [7.64, 9.16],
  [19.69, 21.43],
  [24.53, 26.27],
  [36.22, 37.68],
]) {
  for (let t = start; t < end; t += 0.086 + noise() * 0.032)
    tap(t, 0.11 + 0.024 * noise(), 440 + 115 * noise())
}

// Air under the opening zoom and pullback.
for (const [start, length] of [
  [2.1, 1.04],
  [44.25, 1.03],
  [45.54, 0.63],
]) {
  let low = 0,
    high = 0
  voice(start, length, 0.064, 0, (t) => {
    const u = t / length
    low += (noise() - low) * (0.045 + 0.16 * u)
    high += (low - high) * 0.043
    return (low - high) * sin(PI * u) ** 2
  })
}

for (let i = 0; i < mix.length; i++) {
  const fade = Math.min(1, (mix.length - i) / (rate * 2 * 0.52))
  mix[i] = Math.tanh(mix[i] * 1.15) * 0.85 * fade
}
fs.writeFileSync(process.argv[2], Buffer.from(mix.buffer))
