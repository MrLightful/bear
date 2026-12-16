const assert = require('node:assert/strict')
const { execFileSync } = require('node:child_process')
const chapters = require('./chapters.json')
const file = process.argv[2] ?? 'Bear.mp4'
const { streams } = JSON.parse(
  execFileSync('ffprobe', ['-v', 'error', '-show_streams', '-of', 'json', file]),
)
assert.equal(streams.length, 2, 'Expected video and stereo soundtrack')
const [v, audio] = streams
assert.equal(audio.codec_name, 'aac')
assert.equal(audio.channels, 2)
assert.equal(Number(audio.sample_rate), 48000)
assert.ok(Math.abs(Number(audio.duration) - 48) < 0.025)
assert.equal(v.codec_name, 'h264')
assert.equal(v.pix_fmt, 'yuv420p')
assert.equal(v.width, 1920)
assert.equal(v.height, 1080)
assert.equal(v.avg_frame_rate, '30/1')
assert.equal(Number(v.duration), 48)
assert.equal(Number(v.nb_frames), 1440)
assert.equal(chapters[0][0], 0)
let previous = -1
for (const [start, name] of chapters) {
  assert.ok(Number.isFinite(start) && start > previous && start < Number(v.duration), name)
  previous = start
}
console.log('Verified 1080p30 video with stereo audio, 48 seconds and ' + chapters.length + ' chapter timestamps.')
