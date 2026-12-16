// Original 24-bar score at 120 BPM. All cue times use elapsed video seconds.
const fs = require('node:fs')
const rate = 48000
const mix = new Float32Array(48 * rate * 2)
const { sin, exp, PI } = Math
const tau = 2 * PI
let seed = 637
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

function keys(at, midi, volume, decay, pan = 0) {
  const pitch = tau * 440 * 2 ** ((midi - 69) / 12)
  voice(at, decay * 5, volume, pan, (t) => {
    const phase = pitch * t
    const tine = sin(phase * 2.003) * exp(-t * 9)
    return (
      (1 - exp(-t * 245)) *
      exp(-t / decay) *
      (0.64 * sin(phase + 0.45 * tine) + 0.36 * sin(phase * 1.002) + 0.18 * tine)
    )
  })
}

// Four-beat bars at 120 BPM. The final two bars leave room for the logo.
const beat = 60 / 120
const hz = (midi) => 440 * 2 ** ((midi - 69) / 12)
const D = [38, 54, 57, 64, 69],
  G = [31, 55, 59, 62, 69]
const Bm = [35, 54, 57, 62, 66],
  A = [33, 52, 57, 62, 64]
const bars = [D, G, Bm, A, D, G, Bm, A, G, A, Bm, D, G, A, Bm, A, D, G, Bm, A, G, A, D, D]

// A short glassy pluck with a bright attack and a softly detuned tail.
function pluck(at, note, level, pan) {
  const omega = tau * hz(note)
  voice(at, 0.93, level, pan, (t) => {
    const phase = omega * t
    return (
      (1 - exp(-480 * t)) *
      exp(-6.8 * t) *
      (0.62 * sin(phase + 0.87 * exp(-18 * t) * sin(2 * phase)) +
        0.38 * sin(phase * 1.004) +
        0.19 * sin(phase * 3) * exp(-16 * t))
    )
  })
}

// The three-note opening motif returns at the big reveals and in the sign-off.
const motif = [
  [69, 76, 78],
  [74, 71, 69],
  [66, 69, 74],
  [76, 73, 69],
]
bars.forEach(([root, ...notes], bar) => {
  const at = bar * 4 * beat
  const lift = (bar >= 8 && bar < 12) || (bar >= 16 && bar < 22)
  const space = bar === 7 || bar === 15 || bar >= 22
  notes.forEach((midi, i) => {
    const omega = tau * hz(midi)
    voice(at, 2.32, 0.033, (i - 1.5) * 0.46, (t) => {
      const x = omega * t
      const swell = (1 - exp(-t * 9)) * exp(-5 * Math.max(0, t - 1.85))
      const pulse = 0.78 - 0.22 * Math.cos((tau * t) / beat)
      return swell * pulse * (sin(x) + 0.43 * sin(x * 0.996) + 0.22 * sin(2 * x))
    })
    keys(at + 0.01 * i, midi, 0.069, space ? 0.56 : 0.25, (i - 1.5) * 0.23)
  })
  if (space) return
  if (bar < 4 || lift) {
    motif[[38, 31, 35, 33].indexOf(root)].forEach((note, i) =>
      pluck(at + [0.25, 0.625, 1.25][i], note, 0.1, 0.16),
    )
  }
  const sequence = lift ? [0, 2, 1, 3, 0, 2, 3, 1] : [0, 2, 1, 3]
  sequence.forEach((index, i) => {
    const time = lift ? 0.125 + i * 0.25 : [0.25, 0.75, 1.25, 1.75][i]
    pluck(at + time, notes[index], i % 2 ? 0.064 : 0.049, i % 2 ? -0.46 : 0.45)
  })
})

// Dotted-eighth stereo repeats only on the melodic layers.
const delay = 2 * rate * beat * 0.75
for (let i = delay; i < mix.length; i += 2) {
  mix[i] += 0.21 * mix[i - delay + 1]
  mix[i + 1] += 0.16 * mix[i - delay]
}

function bass(at, midi, hold, accent) {
  const f = tau * hz(midi)
  voice(at, hold + 0.1, accent, 0, (t) => {
    const phase = f * (t + 0.003 * (1 - exp(-55 * t)))
    return (
      Math.tanh(1.6 * sin(phase) + 0.48 * sin(2 * phase) + 0.15 * sin(3 * phase)) *
      (1 - exp(-100 * t)) *
      exp(-2.3 * t - 42 * Math.max(0, t - hold))
    )
  })
}
function kick(at, level) {
  voice(at, 0.38, level, 0, (t) => {
    const body = sin(tau * (49 * t + 2.1 * (1 - exp(-48 * t))))
    return (1 - exp(-2000 * t)) * (Math.tanh(1.5 * body) * exp(-12 * t) + 0.34 * noise() * exp(-260 * t))
  })
}
function snare(at, level) {
  let lp = 0
  voice(at, 0.29, level, 0.04, (t) => {
    const n = noise()
    lp += 0.17 * (n - lp)
    const body = sin(tau * (184 * t + 0.35 * (1 - exp(-80 * t))))
    return 0.72 * body * exp(-26 * t) + (n - lp) * exp(-15 * t)
  })
  for (const [i, lag] of [0.008, 0.019, 0.032].entries()) {
    let last = 0
    voice(at + lag, 0.18, level * 0.62, i % 2 ? 0.52 : -0.5, (t) => {
      last += 0.48 * (noise() - last)
      return last * exp(-22 * t)
    })
  }
}
function hat(at, level, decay, pan = -0.3) {
  let last = 0
  voice(at, 5 * decay, level, pan, (t) => {
    const x = noise(),
      high = x - last
    last = x
    return high * exp(-t / decay) * (1 - exp(-1000 * t))
  })
}

bars.forEach(([root], bar) => {
  const at = bar * beat * 4
  const lift = (bar >= 8 && bar < 12) || (bar >= 16 && bar < 22)
  const pause = bar === 7 || bar === 15 || bar === 21
  if (bar >= 22) {
    bass(at, root, 0.54, 0.15)
    if (bar === 22) kick(at, 0.24)
    return
  }
  const beats = pause ? [0, 1] : lift ? [0, 1, 2, 3] : [0, 2, 3.5]
  beats.forEach((b) => kick(at + b * beat, b === 0 ? 0.285 : 0.225))
  bass(at + 0.049, root, 0.31, 0.144)
  bass(at + 0.75, root + 12, 0.13, 0.095)
  if (!pause) {
    bass(at + 1.054, root, 0.25, 0.139)
    bass(at + 1.625, root + 7, 0.15, 0.09)
  }
  if (bar < 2) return
  snare(at + 0.505, 0.097)
  if (!pause) snare(at + 1.505, 0.119)
  for (let i = 0; i < (pause ? 4 : 8); i++) {
    hat(at + i * 0.25, i % 2 ? 0.031 : 0.014, i % 2 ? 0.039 : 0.016)
    if (lift && i % 2) hat(at + i * 0.25 + 0.125, 0.014, 0.012, 0.33)
  }
  if (pause) {
    // Rising filtered air into the next phrase.
    let low = 0
    voice(at + 0.75, 1.25, 0.075, 0.14, (t) => {
      low += (noise() - low) * (0.045 + t * 0.17)
      return low * t * t * 0.58
    })
  }
  if (bar === 8 || bar === 16) hat(at, 0.028, 0.26, 0.37)
})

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

// Air under the opening zoom and pullback, then a matching logo cadence.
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
for (const [at, pitch] of [
  [38.48, 69],
  [43.33, 73],
  [43.51, 76],
  [46.04, 69],
  [46.23, 76],
  [46.49, 78],
]) {
  keys(at, pitch, 0.108, 0.4, 0.12)
}

for (let i = 0; i < mix.length; i++) {
  const fade = Math.min(1, (mix.length - i) / (rate * 2 * 0.52))
  mix[i] = Math.tanh(mix[i] * 1.15) * 0.85 * fade
}
fs.writeFileSync(process.argv[2], Buffer.from(mix.buffer))
