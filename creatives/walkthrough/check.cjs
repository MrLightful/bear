const { chromium } = require('playwright-core')
;(async () => {
  let b = await chromium.launch({ channel: 'chrome', headless: true })
  try {
    let page = await b.newPage()
    await page.goto(require('node:url').pathToFileURL('Bear.html').href)
    await page.waitForFunction(() => document.querySelector('video').readyState >= 2)
    for (let [at, name] of require('./chapters.json')) {
      await page.getByRole('button', { name }).click()
      await page.waitForFunction((t) => {
        let v = document.querySelector('video')
        return !v.paused && !v.seeking && v.currentTime >= t && v.currentTime < t + 1
      }, at)
      console.log('passed', name)
    }
  } finally {
    await b.close()
  }
})()
