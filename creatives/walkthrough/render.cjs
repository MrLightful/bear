const { createCanvas, loadImage, GlobalFonts } = require('@napi-rs/canvas'),
  fs = require('fs'),
  { once } = require('events')
for (const w of ['Regular', 'Bold'])
  GlobalFonts.registerFromPath('assets/NunitoSans-' + w + '.ttf', 'Nunito')
const C = createCanvas(1920, 1080),
  g = C.getContext('2d'),
  W = 1696,
  H = 696,
  X = 112,
  Y = 268
const clamp = (x) => Math.max(0, Math.min(1, x)),
  ease = (x) => x * x * x * (10 + x * (-15 + 6 * x)),
  mix = (a, b, u) => a + (b - a) * u
let t,
  logo,
  photos = {},
  ink = '#231912',
  orange = '#ffae62'
const p = (at, d) => clamp((t - at) / d),
  q = (at, d) => ease(p(at, d))
function box(x, y, w, h, r, color) {
  g.fillStyle = color
  g.beginPath()
  g.roundRect(x, y, w, h, r)
  g.fill()
}
function label(s, x, y, size, bold = false, color = ink) {
  g.font = (bold ? 'bold ' : '') + size + 'px Nunito'
  g.fillStyle = color
  g.fillText(s, x, y)
  return g.measureText(s).width
}
function tween(keys) {
  let [at, ...a] = keys[0]
  for (let [b, d, ...v] of keys.slice(1)) {
    let k = q(b, d)
    a = a.map((n, i) => mix(n, v[i], k))
  }
  return a
}
function pointer(x, y, clicks) {
  g.save()
  g.translate(x, y)
  for (let at of clicks) {
    let k = p(at, 0.5)
    if (k > 0 && k < 1) {
      g.strokeStyle = 'rgba(255,177,94,' + (1 - k) + ')'
      g.lineWidth = 5
      g.beginPath()
      g.arc(0, 0, 12 + k * 52, 0, Math.PI * 2)
      g.stroke()
    }
  }
  let s = 1 - 0.23 * Math.max(...clicks.map((at) => Math.sin(Math.PI * p(at - 0.1, 0.22))))
  g.scale(s, s)
  g.shadowColor = '#0009'
  g.shadowBlur = 9
  g.shadowOffsetY = 4
  g.fillStyle = orange
  g.lineWidth = 3
  g.lineJoin = 'round'
  g.strokeStyle = '#231912'
  g.beginPath()
  for (let [a, b] of [
    [0, 0],
    [3, 46],
    [15, 34],
    [26, 55],
    [35, 50],
    [24, 30],
    [42, 28],
  ])
    g.lineTo(a, b)
  g.closePath()
  g.fill()
  g.stroke()
  g.restore()
}
function frame(time) {
  t = time
  g.fillStyle = '#ffead2'
  g.fillRect(0, 0, 1920, 1080)
  // A single moving crop carries the full window into the Skills chapter.
  const travel = q(-11.94, 1.27),
    out = q(-12.08, 0.54),
    enter = q(-11.09, 0.51)
  const start = 0.946 + 0.028 * q(-14, 3)
  const back = q(30.21, 1.19),
    close = q(31.47, 0.76),
    exit = q(30.06, 0.43)
  const baseLeft = mix(1852 - 1440 * start, X, travel),
    baseTop = mix(540 - 476 * start, Y, travel)
  const baseWidth = mix(1440 * start, W, travel),
    baseHeight = mix(952 * start, H, travel),
    radius = mix(mix(18, 30, travel), 86, close)
  const width = mix(mix(baseWidth, 1368, back), 172, close),
    height = mix(mix(baseHeight, 904.4, back), 172, close)
  const left = mix(baseLeft, (1920 - width) / 2, back),
    top = mix(baseTop, (1080 - height) / 2, back)
  if (out < 1) {
    g.save()
    g.globalAlpha = 1 - out
    g.translate(-90 * out, -16 * out)
    g.drawImage(logo, 70, 177, 268, 77)
    g.letterSpacing = '-2px'
    label('Your coding', 70, 432, 69, true)
    label('workspace', 70, 509, 69, true)
    g.letterSpacing = '0px'
    label('Track conversations,', 73, 613, 34)
    label('review changes and', 73, 660, 34)
    label('run tests in Bear.', 73, 707, 34)
    g.restore()
  }
  g.save()
  g.globalAlpha = enter * (1 - exit)
  g.drawImage(logo, 1570, 111 + 22 * (1 - enter), 230, (230 * 24) / 84)
  g.restore()
  let i = Math.max(
    1,
    shots.findLastIndex(([at]) => at <= t),
  )
  let [at, title, note] = shots[i]
  if (t >= 0 && t < 5)
    note =
      t < 1.8
        ? 'Working · Running or queued'
        : t < 3.38
          ? 'Needs attention · Answer a question or approve a request'
          : 'Ready · New, completed or stopped'
  let show = i === 1 ? enter : 1 - Math.pow(1 - p(at, 0.46), 4),
    hide = Math.max(exit, q((shots[i + 1]?.[0] ?? 99) - 0.21, 0.21))
  g.save()
  g.globalAlpha = (i ? show : 1) * (1 - hide)
  g.translate(0, (i === 1 ? -18 * (1 - show) : 26 * (1 - show)) - hide * 15)
  g.letterSpacing = '-2.8px'
  label(title, 116, 146, 82, true)
  g.letterSpacing = '0px'
  label(note, 120, 212, 39, false, '#59412f')
  g.restore()
  if (close < 1) {
    g.save()
    g.globalAlpha = 1 - close
    g.shadowColor = '#62290045'
    g.shadowBlur = 54
    g.shadowOffsetY = 21
    box(left, top, width, height, radius, '#100e0d')
    g.restore()
    g.save()
    box(left, top, width, height, radius, '#100e0d')
    g.clip()
    let [cx, cy, endScale] = tween(camera)
    const z = mix(mix(start, endScale * 0.84, travel), 0.95, back) * (1 - 0.24 * close)
    const dx =
        left +
        mix(travel * Math.min(0, Math.max(W - 1440 * z, W / 2 - cx * z)), (width - 1440 * z) / 2, back),
      dy =
        top +
        mix(travel * Math.min(0, Math.max(H - 952 * z, H / 2 - cy * z)), (height - 952 * z) / 2, back)
    g.translate(dx, dy)
    g.scale(z, z)
    g.imageSmoothingQuality = 'high'
    scene()
    if (close) {
      g.fillStyle = 'rgba(35,25,18,' + close + ')'
      g.fillRect(0, 0, 1440, 952)
    }
    g.restore()
    let [x, y] = tween(mouse)
    if (t < -11) {
      x = mix(665, 66, q(-12.62, 1.62))
      y = mix(393, 188, q(-12.62, 1.62))
    }
    g.save()
    g.globalAlpha = 1 - exit
    if (x * z + dx > X && x * z + dx < X + W - 32 && y * z + dy > Y && y * z + dy < Y + H - 46)
      pointer(x * z + dx, y * z + dy, clicks)
    g.restore()
    g.save()
    g.globalAlpha = enter * (1 - exit)
    g.translate(0, 14 * (1 - enter))
    let gap = 12,
      segment = (W + gap) / shots.length - gap
    for (let j = 0; j < shots.length; j++) {
      let a = shots[j][0],
        b = shots[j + 1]?.[0] ?? 30.06,
        x = X + j * (segment + gap)
      box(x, 1017, segment, 6, 3, '#debf9f')
      let w = segment * p(a, b - a)
      if (w > 0) box(x, 1017, w, 6, 3, ink)
    }
    g.restore()
  }
  if (t > 31.82) {
    const mark = q(31.99, 0.24),
      open = q(32.14, 0.62),
      url = q(32.48, 0.48)
    const size = 172,
      x = 874 - 215 * open,
      y = 454 - 41 * open
    g.save()
    g.globalAlpha = mark
    box(873, 453, 174, 174, 87, '#ffead2')
    g.drawImage(logo, 0, 0, 240, 240, x, y, size, size)
    if (open > 0) g.drawImage(logo, 240, 0, 600 * open, 240, x + size, y, 430 * open, size)
    g.globalAlpha = url
    g.textAlign = 'center'
    label('github.com/MrLightful/bear', 960, 681 - 18 * url, 40, false, '#59412f')
    g.globalAlpha = q(32.04, 0.37)
    label('Music · “Breath” (edited) by KV · www.free-stock-music.com · CC BY 4.0', 960, 966, 26, false, '#59412f')
    g.restore()
  }
}
async function main() {
  logo = await loadImage(
    Buffer.from(
      fs
        .readFileSync('assets/bear-wordmark.svg', 'utf8')
        .replace('width="84" height="24"', 'width="840" height="240"')
        .replace('<style>', '<style>path {fill:#231912}'),
    ),
  )
  for (let file of files) photos[file] = await loadImage('assets/' + file + '.png')
  if (process.argv[2] === '--preview') {
    let times = process.argv.slice(3).map(Number)
    if (!times.length) times = [1, 5, 11, 15, 23, 26, 33, 39, 42, 47]
    if (!times.every((v) => Number.isFinite(v) && v >= 0 && v < 48))
      throw Error('Use timestamps in seconds from 0 to under 48')
    let grid = createCanvas(1200, Math.ceil(times.length / 2) * 338),
      c = grid.getContext('2d')
    times.forEach((v, i) => {
      frame(v - offset)
      c.drawImage(C, (i % 2) * 600, Math.floor(i / 2) * 338, 600, 338)
    })
    fs.writeFileSync('sheet.png', grid.toBuffer('image/png'))
    return
  }
  for (let i = -offset * 30; i < duration * 30; i++) {
    frame(i / 30)
    if (!process.stdout.write(C.data())) await once(process.stdout, 'drain')
  }
}
// The animation clock starts 14 seconds before the sidebar sequence.
const offset = 14,
  duration = 48 - offset
const shots = require('./chapters.json').map(([at, ...rest]) => [at - offset, ...rest])
const files = ['demo']
const camera = [
  [0, 274, 157, 2.08],
  [-10.36, 0.71, 458, 180, 2.18],
  [-7.74, 0.78, 284, 174, 2.13],
  [-6.91, 0.73, 691, 368, 2.16],
  [-3.87, 0.67, 691, 211, 2.1],
  [-1.76, 0.8, 710, 288, 2.14],
  [-0.38, 0.96, 160, 769, 2.26],
  [1.23, 0.87, 160, 276, 2.26],
  [4.8, 0.9, 695, 515, 2.12],
  [9.85, 0.7, 695, 515, 2.12],
  [12.99, 0.89, 1270, 599, 2.85],
  [15.85, 1, 1130, 120, 2.35],
  [18.2, 0.85, 699, 199, 2.13],
  [20.8, 1.05, 690, 790, 2.12],
  [24, 0.75, 599, 803, 2.58],
  [25.67, 0.9, 695, 389, 2.13],
  [28.45, 0.58, 700, 363, 2.1],
]
const mouse = [
  [0, 66, 188],
  [-10.39, 0.78, 415, 145],
  [-9.4, 0.45, 590, 167],
  [-8.91, 0.42, 432, 244],
  [-7.89, 0.77, 63, 106],
  [-6.96, 0.71, 391, 336],
  [-6.07, 0.52, 600, 408],
  [-4.74, 0.73, 883, 450],
  [-3.77, 0.71, 676, 298],
  [-2.75, 0.68, 994, 308],
  [-1.5, 0.8, 839, 365],
  [-0.38, 0.96, 195, 878],
  [1.23, 0.87, 176, 313],
  [3.1, 0.64, 207, 379],
  [5, 0.64, 359, 576],
  [5.93, 0.55, 753, 614],
  [7.4, 0.66, 1042, 637],
  [8.5, 0.75, 644, 508],
  [10, 0.48, 361, 576],
  [10.6, 0.52, 612, 619],
  [12.17, 0.7, 1042, 637],
  [13.19, 0.83, 1344, 689],
  [15.8, 1.16, 1244, 63],
  [17.29, 0.68, 1164, 166],
  [18.4, 0.86, 885, 271],
  [20.61, 1.22, 346, 717],
  [22, 0.52, 720, 862],
  [24, 0.67, 542, 845],
  [25.68, 0.97, 685, 489],
  [27.22, 0.88, 424, 440],
  [28.65, 0.7, 623, 404],
]
const clicks = require('./clicks.json').map((seconds) => Number((seconds - offset).toFixed(2)))
const bg = '#0c0a09'
function crop(x, y, w, h, a = x, b = y) {
  g.drawImage(photos.demo, 2 * x, 2 * y, 2 * w, 2 * h, a, b, w, h)
}
function type(s, at, d, x, y, mono = false) {
  let n = Math.floor(s.length * p(at, d)),
    v = s.slice(0, n)
  g.font = mono ? '12px Menlo' : '14px Nunito'
  g.fillStyle = '#fafaf9'
  g.fillText(v, x, y)
  box(x + g.measureText(v).width + 1, y - 13, 1.3, 16, 0, orange)
}
function send(x, y) {
  box(x - 16, y - 16, 32, 32, 16, '#fafaf9')
  g.strokeStyle = bg
  g.lineWidth = 1.6
  g.beginPath()
  g.moveTo(x, y + 7)
  g.lineTo(x, y - 7)
  g.moveTo(x - 6, y - 1)
  g.lineTo(x, y - 7)
  g.lineTo(x + 6, y - 1)
  g.stroke()
}
// Replace the fixture model in the captured composer at every camera scale.
function modelPicker(x, baseline) {
  const width = label('6.3 Astra', x, baseline, 14, false, white)
  crop(447, 626, 70, 23, x + width + 4, baseline - 14)
}
function scene() {
  crop(0, 0, 1440, 952)
  box(366, 625, 151, 25, 0, bg)
  modelPicker(369, 642)
  if (t < -1.87) {
    intro()
    return
  }
  if (t >= 0 && t < 5) statusSidebar()
  if (t >= 25.86) {
    suggest()
    return
  }
  // Empty composer, sent message and command output move independently.
  box(306, 115, 779, 427, 0, bg)
  if (t >= -1.87) {
    let k = q(-1.87, 0.42)
    crop(675, 191, 396, 64, 675, 191 + 95 * (1 - k))
    if (t > -1.43) crop(336, 275, 704 * q(-1.43, 0.81), 106)
    if (t > -0.77) {
      g.save()
      g.translate(343, 398)
      g.rotate(t * 5)
      g.strokeStyle = '#d3cbc6'
      g.lineWidth = 1
      g.beginPath()
      g.arc(0, 0, 4, 0, 4.5)
      g.stroke()
      g.restore()
      label((t + 1.87).toFixed(1) + 's', 356, 403, 13, false, '#b6ada5')
    }
  } else {
    label('Webhook delivery retries', 495, 430, 34, true, '#fafaf9')
    label('relay   /   webhook-retries', 601, 467, 16, false, '#bcb6b2')
    box(1021, 618, 42, 41, 0, bg)
    send(1042, 638)
  }
  if (t >= 8.2) {
    let k = q(8.2, 0.36)
    crop(318, 421, 758, 77, 318, 421 + 35 * (1 - k))
    crop(318, 529, 758, 12, 318, 490 + 35 * (1 - k))
  }
  for (let [a, b, s] of [
    [5.64, 8.2, 'Add a test for a past Retry-After date.'],
    [10.48, 13.04, '/btw Does each attempt have its own timeout?'],
  ]) {
    if (t >= a && t < b) {
      box(339, 559, 410, 33, 0, bg)
      type(s, a + 0.05, (b - a) * 0.68, 346, 581)
      if (a > 4) crop(958, 612, 103, 49, 921, 612)
      send(1042, 638)
    }
  }
  box(1097, 42, 334, 445, 8, bg)
  if (t < 17.08) {
    crop(1101, 46, 216, 31)
    box(1217, 45, 83, 32, 0, bg)
    label('Changes', 1225, 65, 12, false, t > 16.8 ? orange : '#ddd6d1')
    label('3', 1275, 65, 12, false, '#bcb6b2')
    label('relay', 1114, 107, 16, true, '#fafaf9')
    label('webhook-retries', 1114, 133, 14, false, '#bcb6b2')
  } else {
    crop(1098, 43, 331, 72)
    for (let i = 0; i < 3; i++) {
      let k = q(17.08 + i * 0.07, 0.26)
      if (k) crop(1100, 119 + i * 32, 325, 32, 1100 + 12 * (1 - k), 119 + i * 32)
    }
    if (t > 17.74 && t < 18.4) box(1101, 151, 324, 31, 6, '#ffae6226')
  }
  if (t < 13.04) box(1097, 498, 334, 445, 8, bg)
  else {
    if (t < 14.5) {
      box(1100, 534, 327, 192, 0, bg)
      crop(1140, 536, 283, 68, 1140, 536 + (1 - q(13.04, 0.65)) * 35)
      let k = p(13.78, 0.66)
      if (k) crop(1101, 610, 323, 73 * k)
    }
    let a = q(13.04, 0.55) * (1 - q(18, 0.13))
    box(0, 0, 1095, 952, 0, 'rgba(0,0,0,' + 0.69 * a + ')')
  }
  if (t >= 18.13) {
    box(305, 82, 782, 601, 8, bg)
    crop(309, 83, 74, 33)
    box(385, 85, 153, 28, 7, '#292524')
    label('src/delivery.py   ×', 400, 104, 14, true, 'white')
    label('src/delivery.py', 327, 150, 15, true, '#fafaf9')
    const rows = [
      '@@ -1,2 +1,2 @@',
      '  def should_retry(status):',
      '-     return False',
      '+     return status in (429, 503)',
    ]
    rows.forEach((v, i) => {
      let y = 171 + 29 * i
      box(319, y, 752, 29, 0, ['#1c1917', bg, '#421d21', '#123422'][i])
      g.font = '14px Menlo'
      g.fillStyle = ['#bcb5ae', '#fafaf9', '#ffa39d', '#a5efb8'][i]
      g.fillText(v, 359, y + 20)
    })
  }
  box(308, 736, 628, 204, 0, bg)
  if (t < 21.91) {
    box(310, 697, 73, 34, 0, bg)
    label('Terminal', 320, 721, 14, false, t > 21.6 ? orange : '#fafaf9')
  } else {
    g.font = '12px Menlo'
    g.fillStyle = 'white'
    g.fillText('relay $', 317, 756)
    if (t < 23.96) type('python3 -m unittest discover -s tests', 22.22, 1.46, 375, 756, true)
    else {
      g.fillText('python3 -m unittest discover -s tests', 375, 756)
      let k = p(24.07, 0.36)
      if (k) crop(313, 762, 612, 110 * k)
      if (t > 24.48) {
        let f = q(24.48, 0.35)
        box(311, 826, 26 * f, 20, 4, '#63ce913d')
      }
    }
  }
}
const white = '#fafaf9',
  muted = '#bbb4ac',
  line = '#35302d'
function control(x, y, w, s, primary = false, hover = false) {
  box(x, y, w, 31, 7, primary ? white : hover ? '#514841' : '#292524')
  g.save()
  g.textAlign = 'center'
  label(s, x + w / 2, y + 21, 14, true, primary ? bg : white)
  g.restore()
}
function statusSidebar() {
  // Keep the screenshot's top and bottom groups fixed. Only the camera moves.
  for (const [start, end, y, height] of [
    [0, 1.8, 829, 70],
    [1.8, 3.38, 251, 73],
    [3.38, 5, 332, 97],
  ]) {
    const opacity = q(start, 0.24) * (1 - q(end - 0.24, 0.24))
    if (!opacity) continue
    g.save()
    g.globalAlpha = opacity
    box(18, y, 267, height, 8, '#ffb66126')
    box(18, y + 4, 3, height - 8, 2, orange)
    g.restore()
  }
}
function intro() {
  if (t < -10.46) return
  box(303, 39, 1130, 907, 10, bg)
  if (t < -7.03) {
    box(19, 175, 264, 27, 6, '#ffffff17')
    if (t < -8.36) {
      label('Skills', 337, 76, 18, true, white)
      box(337, 124, 557, 39, 8, line)
      box(338, 125, 555, 37, 7, bg)
      if (t < -9.56) label('Search skills', 352, 149, 15, false, muted)
      else type('accessibility', -9.56, 0.62, 352, 149)
      if (t < -9.04) {
        control(337, 176, 82, 'All time')
        label('Trending', 438, 197, 14, false, muted)
        label('Hot', 530, 197, 14, false, muted)
      } else label('Search results', 338, 198, 15, true, muted)
      const rows =
        t < -9.04
          ? [
              ['find-skills', 'vercel-labs/skills'],
              ['frontend-design', 'anthropics/skills'],
            ]
          : [['accessibility', 'addyosmani/web-quality-skills']]
      rows.forEach(([a, b], i) => {
        let y = 215 + i * 66
        if (t > -8.73) box(335, y, 555, 61, 7, '#292524')
        label(a, 350, y + 25, 16, true, white)
        label(b, 350, y + 46, 13, false, muted)
        label('↗', 855, y + 35, 18, false, muted)
      })
    } else {
      label('‹   Back to skills', 337, 77, 14, true, muted)
      label('accessibility', 338, 142, 24, true, white)
      label('addyosmani/web-quality-skills', 338, 170, 14, false, muted)
      control(733, 119, 148, 'View on skills.sh')
      label('Overview', 338, 216, 16, true, white)
      label(
        'Audit and improve web accessibility following WCAG 2.1 guidelines.',
        338,
        246,
        15,
        false,
        white,
      )
    }
  } else if (t < -3.9) {
    label('Create', 338, 76, 18, true, white)
    label('relay', 337, 269, 17, true, white)
    label('Current checkout', 395, 269, 14, false, muted)
    box(336, 299, 720, 168, 11, line)
    box(337, 300, 718, 166, 10, bg)
    type('Implement the retry policy and run the delivery tests.', -6.38, 1.54, 357, 339)
    modelPicker(358, 450)
    control(802, 424, 143, 'Save to Backlog', false, t > -4.23)
    control(953, 424, 84, 'Start', true)
  } else {
    box(20, 202, 264, 27, 6, '#ffffff16')
    label('Backlog', 337, 83, 20, true, white)
    control(934, 61, 118, '+ New draft')
    let y = 163 + 18 * (1 - q(-3.9, 0.37))
    box(335, y, 720, 179, 10, line)
    box(336, y + 1, 718, 177, 9, bg)
    label('Implement the retry policy and run the delivery tests.', 355, y + 42, 17, false, white)
    label('relay    /    Current checkout', 355, y + 82, 14, false, muted)
    label('Details  ⌄', 356, y + 148, 14, false, muted)
    label('Delete draft', 756, y + 148, 14, false, muted)
    control(857, y + 127, 71, 'Edit')
    control(937, y + 127, 98, 'Start  →', true)
  }
}
function suggest() {
  box(305, 117, 782, 425, 0, bg)
  crop(331, 278, 719, 101, 331, 173)
  box(715, 237, 105, 30, 0, bg)
  label('Completed', 724, 258, 13, false, '#82d9a5')
  label(
    'All tests passed, including the new case for a past Retry-After date.',
    341,
    331,
    16,
    false,
    white,
  )
  if (t < 28.32) {
    let y = 385 + 20 * (1 - q(26.01, 0.47))
    label("What's next?", 341, y, 15, true, muted)
    control(341, y + 30, 149, 'Update docs', false, t > 27.8)
    control(499, y + 30, 164, 'Commit changes')
    box(1017, 613, 49, 47, 0, bg)
    send(1042, 638)
  } else {
    let y = 416 + 47 * (1 - q(28.32, 0.42))
    box(653, y, 404, 46, 11, '#302c29')
    label('Update the webhook docs to explain the retry policy.', 669, y + 29, 15, false, white)
    if (t >= 29.33) {
      const done = q(29.33, 0.35)
      box(336, 477, 347 * done, 38, 6, '#63ce9112')
      g.save()
      g.globalAlpha = done
      label('✓', 345, 502, 17, true, '#82d9a5')
      label('Updated the retry policy in docs/webhooks.md.', 368, 501, 14, false, white)
      g.restore()
      box(1017, 613, 49, 47, 0, bg)
      send(1042, 638)
      box(21, 829, 264, 74, 6, bg)
      crop(21, 332, 261, 28)
      box(80, 336, 36, 22, 0, bg)
      label('(3)', 82, 352, 12, false, muted)
      crop(21, 859, 263, 36, 21, 435)
      crop(22, 833, 258, 27)
      box(97, 835, 27, 21, 0, bg)
      label('(0)', 99, 850, 12, false, muted)
    } else if (t > 28.8) {
      g.save()
      g.translate(348, 496)
      g.rotate(t * 6)
      g.strokeStyle = orange
      g.lineWidth = 1.6
      g.beginPath()
      g.arc(0, 0, 6, 0, 4.5)
      g.stroke()
      g.restore()
      label('Working', 364, 501, 14, false, muted)
    }
  }
}
main()
